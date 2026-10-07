pub mod base64;
pub mod concurrent;
pub mod zip;

use crate::interp::invoke_instance_method;
use crate::native::invoke_native;
use crate::vm::{ArrayData, DalvikObject, NativeResource};
use super::common::{map_key_index, objects_equal};
use super::context::NativeContext;

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    if let Some(res) = base64::invoke(ctx) {
        return Some(res);
    }
    if let Some(res) = zip::invoke(ctx) {
        return Some(res);
    }
    if let Some(res) = concurrent::invoke(ctx) {
        return Some(res);
    }

    match (ctx.class, ctx.method) {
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
        ("java/security/Provider", "put")
        | ("java/util/Properties", "put")
        | ("java/util/Hashtable", "put")
        | ("java/util/Map", "put")
        | ("java/util/HashMap", "put")
        | ("java/util/LinkedHashMap", "put")
        | ("java/util/TreeMap", "put")
        | ("java/util/IdentityHashMap", "put")
        | ("java/util/concurrent/ConcurrentHashMap", "put") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            let val_id = ctx.arg(2);
            let found = map_key_index(ctx.vm, this_id, key_id);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                match found {
                    Some(i) => {
                        let old = fields.get(&format!("val_{}", i)).copied().unwrap_or(0);
                        fields.insert(format!("val_{}", i), val_id);
                        return Some(Ok(Some(old as u64)));
                    }
                    None => {
                        let size = fields.get("_size").copied().unwrap_or(0);
                        fields.insert(format!("key_{}", size), key_id);
                        fields.insert(format!("val_{}", size), val_id);
                        fields.insert("_size".to_string(), size + 1);
                    }
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/security/Provider", "get")
        | ("java/util/Properties", "get")
        | ("java/util/Hashtable", "get")
        | ("java/util/Map", "get")
        | ("java/util/HashMap", "get")
        | ("java/util/LinkedHashMap", "get")
        | ("java/util/TreeMap", "get")
        | ("java/util/IdentityHashMap", "get")
        | ("java/util/concurrent/ConcurrentHashMap", "get") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            if let Some(i) = map_key_index(ctx.vm, this_id, key_id) {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    return Some(Ok(Some(
                        fields.get(&format!("val_{}", i)).copied().unwrap_or(0) as u64,
                    )));
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/security/Provider", "containsKey")
        | ("java/util/Properties", "containsKey")
        | ("java/util/Hashtable", "containsKey")
        | ("java/util/Map", "containsKey")
        | ("java/util/HashMap", "containsKey")
        | ("java/util/LinkedHashMap", "containsKey")
        | ("java/util/TreeMap", "containsKey")
        | ("java/util/IdentityHashMap", "containsKey")
        | ("java/util/concurrent/ConcurrentHashMap", "containsKey") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            Some(Ok(Some(
                if map_key_index(ctx.vm, this_id, key_id).is_some() {
                    1
                } else {
                    0
                },
            )))
        }
        ("java/security/Provider", "remove")
        | ("java/util/Properties", "remove")
        | ("java/util/Hashtable", "remove")
        | ("java/util/Map", "remove")
        | ("java/util/HashMap", "remove")
        | ("java/util/LinkedHashMap", "remove")
        | ("java/util/TreeMap", "remove")
        | ("java/util/IdentityHashMap", "remove")
        | ("java/util/concurrent/ConcurrentHashMap", "remove") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            if let Some(i) = map_key_index(ctx.vm, this_id, key_id) {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    let old = fields.get(&format!("val_{}", i)).copied().unwrap_or(0);
                    let last = fields.get("_size").copied().unwrap_or(1) - 1;
                    if i != last {
                        let lk = fields.get(&format!("key_{}", last)).copied().unwrap_or(0);
                        let lv = fields.get(&format!("val_{}", last)).copied().unwrap_or(0);
                        fields.insert(format!("key_{}", i), lk);
                        fields.insert(format!("val_{}", i), lv);
                    }
                    fields.remove(&format!("key_{}", last));
                    fields.remove(&format!("val_{}", last));
                    fields.insert("_size".to_string(), last);
                    return Some(Ok(Some(old as u64)));
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/security/Provider", "size")
        | ("java/util/Properties", "size")
        | ("java/util/Hashtable", "size")
        | ("java/util/Map", "size")
        | ("java/util/HashMap", "size")
        | ("java/util/LinkedHashMap", "size")
        | ("java/util/TreeMap", "size")
        | ("java/util/IdentityHashMap", "size")
        | ("java/util/concurrent/ConcurrentHashMap", "size") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                return Some(Ok(Some(fields.get("_size").copied().unwrap_or(0) as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/util/Map", "entrySet")
        | ("java/util/HashMap", "entrySet")
        | ("java/util/LinkedHashMap", "entrySet")
        | ("java/util/IdentityHashMap", "entrySet")
        | ("java/util/concurrent/ConcurrentHashMap", "entrySet") => {
            let this_id = ctx.this();
            let pairs: Vec<(u32, u32)> = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let size = fields.get("_size").copied().unwrap_or(0);
                    (0..size)
                        .map(|i| {
                            let k = fields.get(&format!("key_{}", i)).copied().unwrap_or(0);
                            let v = fields.get(&format!("val_{}", i)).copied().unwrap_or(0);
                            (k, v)
                        })
                        .collect()
                }
                _ => Vec::new(),
            };
            let mut entry_ids = Vec::new();
            for (k, v) in pairs {
                let mut efields = std::collections::HashMap::new();
                efields.insert("key".to_string(), k);
                efields.insert("value".to_string(), v);
                let eid = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: "Ljava/util/AbstractMap$SimpleEntry;".to_string(),
                    fields: efields,
                });
                entry_ids.push(eid);
            }
            let mut sfields = std::collections::HashMap::new();
            for (i, eid) in entry_ids.iter().enumerate() {
                sfields.insert(format!("elem_{}", i), *eid);
            }
            sfields.insert("_size".to_string(), entry_ids.len() as u32);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/HashSet;".to_string(),
                fields: sfields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/security/Provider", "keySet")
        | ("java/util/Properties", "keySet")
        | ("java/util/Hashtable", "keySet")
        | ("java/util/Map", "keySet")
        | ("java/util/HashMap", "keySet")
        | ("java/util/LinkedHashMap", "keySet")
        | ("java/util/TreeMap", "keySet")
        | ("java/util/IdentityHashMap", "keySet")
        | ("java/util/concurrent/ConcurrentHashMap", "keySet")
        | ("java/util/Properties", "stringPropertyNames") => {
            let this_id = ctx.this();
            let mut sfields = std::collections::HashMap::new();
            let mut n = 0u32;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in 0..size {
                    if let Some(&k) = fields.get(&format!("key_{}", i)) {
                        sfields.insert(format!("elem_{}", n), k);
                        n += 1;
                    }
                }
            }
            sfields.insert("_size".to_string(), n);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/HashSet;".to_string(),
                fields: sfields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/concurrent/ConcurrentHashMap", "computeIfAbsent")
        | ("java/util/HashMap", "computeIfAbsent")
        | ("java/util/Map", "computeIfAbsent") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            let func_id = ctx.arg(2);
            if let Some(i) = map_key_index(ctx.vm, this_id, key_id) {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    return Some(Ok(Some(
                        fields.get(&format!("val_{}", i)).copied().unwrap_or(0) as u64,
                    )));
                }
            }
            let new_val = match invoke_instance_method(ctx.vm, func_id, "apply", &[key_id]) {
                Ok(v) => v as u32,
                Err(e) => return Some(Err(e)),
            };
            if new_val != 0 {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    let size = fields.get("_size").copied().unwrap_or(0);
                    fields.insert(format!("key_{}", size), key_id);
                    fields.insert(format!("val_{}", size), new_val);
                    fields.insert("_size".to_string(), size + 1);
                }
            }
            Some(Ok(Some(new_val as u64)))
        }
        ("java/util/concurrent/ConcurrentHashMap", "forEach")
        | ("java/util/HashMap", "forEach")
        | ("java/util/Map", "forEach") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            let mut pairs = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in 0..size {
                    if let (Some(&k), Some(&v)) = (
                        fields.get(&format!("key_{}", i)),
                        fields.get(&format!("val_{}", i)),
                    ) {
                        pairs.push((k, v));
                    }
                }
            }
            for (k, v) in pairs {
                if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, "accept", &[k, v]) {
                    return Some(Err(e));
                }
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/ConcurrentHashMap", "putIfAbsent")
        | ("java/util/HashMap", "putIfAbsent")
        | ("java/util/Map", "putIfAbsent") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            let val_id = ctx.arg(2);
            if let Some(i) = map_key_index(ctx.vm, this_id, key_id) {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    return Some(Ok(Some(
                        fields.get(&format!("val_{}", i)).copied().unwrap_or(0) as u64,
                    )));
                }
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                fields.insert(format!("key_{}", size), key_id);
                fields.insert(format!("val_{}", size), val_id);
                fields.insert("_size".to_string(), size + 1);
            }
            Some(Ok(Some(0)))
        }
        ("java/util/Optional", "empty") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/Optional;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/Optional", "of") | ("java/util/Optional", "ofNullable") => {
            let val_id = ctx.this();
            let mut fields = std::collections::HashMap::new();
            fields.insert("present".to_string(), 1);
            fields.insert("value".to_string(), val_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/Optional;".to_string(),
                fields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/Optional", "isPresent") | ("java/util/Optional", "isEmpty") => {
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
        ("java/util/Optional", "get") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                return Some(Ok(Some(fields.get("value").copied().unwrap_or(0) as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/util/Optional", "orElse") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if fields.get("present").copied().unwrap_or(0) != 0 {
                    return Some(Ok(Some(fields.get("value").copied().unwrap_or(0) as u64)));
                }
            }
            Some(Ok(Some(other_id as u64)))
        }
        ("java/util/Arrays", "copyOfRange") => {
            let arr_id = ctx.this();
            let from = ctx.arg(1) as usize;
            let to = ctx.arg(2) as usize;
            if let Some(DalvikObject::Array { element_type, data }) = ctx.vm.heap.get(arr_id).cloned()
            {
                let len = to.saturating_sub(from);
                let new_data = match data {
                    ArrayData::Object(mut v) => {
                        v.resize(from.max(v.len()), 0);
                        let mut nv = vec![0u32; len];
                        for i in 0..len {
                            if from + i < v.len() {
                                nv[i] = v[from + i];
                            }
                        }
                        ArrayData::Object(nv)
                    }
                    ArrayData::Int(mut v) => {
                        v.resize(from.max(v.len()), 0);
                        let mut nv = vec![0i32; len];
                        for i in 0..len {
                            if from + i < v.len() {
                                nv[i] = v[from + i];
                            }
                        }
                        ArrayData::Int(nv)
                    }
                    other => other,
                };
                let id = ctx
                    .vm
                    .heap
                    .alloc(DalvikObject::Array { element_type, data: new_data });
                return Some(Ok(Some(id as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/util/Collections", "emptyList") => {
            let id = ctx
                .vm
                .get_static_field("Ljava/util/Collections;", "EMPTY_LIST");
            Some(Ok(Some(id)))
        }
        ("java/util/Collections", "emptySet") => {
            let id = ctx
                .vm
                .get_static_field("Ljava/util/Collections;", "EMPTY_SET");
            Some(Ok(Some(id)))
        }
        ("java/util/Collections", "emptyMap") => {
            let id = ctx
                .vm
                .get_static_field("Ljava/util/Collections;", "EMPTY_MAP");
            Some(Ok(Some(id)))
        }
        ("java/util/Collections", "unmodifiableList")
        | ("java/util/Collections", "unmodifiableSet")
        | ("java/util/Collections", "unmodifiableMap")
        | ("java/util/Collections", "unmodifiableCollection")
        | ("java/util/Collections", "synchronizedList")
        | ("java/util/Collections", "synchronizedSet")
        | ("java/util/Collections", "synchronizedMap") => {
            Some(Ok(Some(ctx.this() as u64)))
        }
        ("java/util/Collections", "singletonList") => {
            let item = ctx.this();
            let mut fields = std::collections::HashMap::new();
            fields.insert("_size".to_string(), 1);
            fields.insert("elem_0".to_string(), item);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/ArrayList;".to_string(),
                fields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/Collections", "singleton") => {
            let item = ctx.this();
            let mut fields = std::collections::HashMap::new();
            fields.insert("_size".to_string(), 1);
            fields.insert("elem_0".to_string(), item);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/HashSet;".to_string(),
                fields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/HashSet", "forEach") | ("java/util/TreeSet", "forEach") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            let mut elems = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in 0..size {
                    if let Some(&e) = fields.get(&format!("elem_{}", i)) {
                        elems.push(e);
                    }
                }
            }
            for e in elems {
                if let Err(err) = invoke_instance_method(ctx.vm, consumer_id, "accept", &[e]) {
                    return Some(Err(err));
                }
            }
            Some(Ok(None))
        }
        ("java/util/TreeMap", "forEach") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            let mut pairs = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in 0..size {
                    if let (Some(&k), Some(&v)) = (
                        fields.get(&format!("key_{}", i)),
                        fields.get(&format!("val_{}", i)),
                    ) {
                        pairs.push((k, v));
                    }
                }
            }
            for (k, v) in pairs {
                if let Err(err) = invoke_instance_method(ctx.vm, consumer_id, "accept", &[k, v]) {
                    return Some(Err(err));
                }
            }
            Some(Ok(None))
        }
        ("java/util/HashSet", "toArray") => {
            let this_id = ctx.this();
            let mut elems = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in 0..size {
                    if let Some(&e) = fields.get(&format!("elem_{}", i)) {
                        elems.push(e);
                    }
                }
            }
            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "[Ljava/lang/Object;".to_string(),
                data: ArrayData::Object(elems),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/ArrayDeque", "push") | ("java/util/ArrayDeque", "addFirst") => {
            let this_id = ctx.this();
            let val_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in (0..size).rev() {
                    if let Some(&e) = fields.get(&format!("elem_{}", i)) {
                        fields.insert(format!("elem_{}", i + 1), e);
                    }
                }
                fields.insert("elem_0".to_string(), val_id);
                fields.insert("_size".to_string(), size + 1);
            }
            Some(Ok(None))
        }
        ("java/util/Deque", "isEmpty") | ("java/util/ArrayDeque", "isEmpty") => {
            let this_id = ctx.this();
            let empty = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("_size").copied().unwrap_or(0) == 0
            } else {
                true
            };
            Some(Ok(Some(empty as u64)))
        }
        ("java/util/AbstractMap", "putAll") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let mut pairs = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(other_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in 0..size {
                    if let (Some(&k), Some(&v)) = (
                        fields.get(&format!("key_{}", i)),
                        fields.get(&format!("val_{}", i)),
                    ) {
                        pairs.push((k, v));
                    }
                }
            }
            for (k, v) in pairs {
                if map_key_index(ctx.vm, this_id, k).is_none() {
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        let size = fields.get("_size").copied().unwrap_or(0);
                        fields.insert(format!("key_{}", size), k);
                        fields.insert(format!("val_{}", size), v);
                        fields.insert("_size".to_string(), size + 1);
                    }
                } else if let Some(i) = map_key_index(ctx.vm, this_id, k) {
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert(format!("val_{}", i), v);
                    }
                }
            }
            Some(Ok(None))
        }
        ("java/security/Provider", "values")
        | ("java/util/Properties", "values")
        | ("java/util/Hashtable", "values")
        | ("java/util/Map", "values")
        | ("java/util/HashMap", "values")
        | ("java/util/LinkedHashMap", "values")
        | ("java/util/TreeMap", "values")
        | ("java/util/IdentityHashMap", "values")
        | ("java/util/concurrent/ConcurrentHashMap", "values") => {
            let this_id = ctx.this();
            let mut sfields = std::collections::HashMap::new();
            let mut n = 0u32;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in 0..size {
                    if let Some(&v) = fields.get(&format!("val_{}", i)) {
                        sfields.insert(format!("elem_{}", n), v);
                        n += 1;
                    }
                }
            }
            sfields.insert("_size".to_string(), n);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/ArrayList;".to_string(),
                fields: sfields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/AbstractMap$SimpleImmutableEntry", "<init>")
        | ("java/util/AbstractMap$SimpleEntry", "<init>") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            let val_id = ctx.arg(2);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("key".to_string(), key_id);
                fields.insert("value".to_string(), val_id);
            }
            Some(Ok(None))
        }
        ("java/util/AbstractMap$SimpleImmutableEntry", "getKey")
        | ("java/util/AbstractMap$SimpleEntry", "getKey")
        | ("java/util/Map$Entry", "getKey") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                return Some(Ok(Some(fields.get("key").copied().unwrap_or(0) as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/util/AbstractMap$SimpleImmutableEntry", "getValue")
        | ("java/util/AbstractMap$SimpleEntry", "getValue")
        | ("java/util/Map$Entry", "getValue") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                return Some(Ok(Some(fields.get("value").copied().unwrap_or(0) as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/security/Provider", "isEmpty")
        | ("java/util/Properties", "isEmpty")
        | ("java/util/Hashtable", "isEmpty")
        | ("java/util/Map", "isEmpty")
        | ("java/util/HashMap", "isEmpty")
        | ("java/util/LinkedHashMap", "isEmpty")
        | ("java/util/TreeMap", "isEmpty")
        | ("java/util/IdentityHashMap", "isEmpty")
        | ("java/util/concurrent/ConcurrentHashMap", "isEmpty") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                return Some(Ok(Some(
                    if fields.get("_size").copied().unwrap_or(0) == 0 {
                        1
                    } else {
                        0
                    },
                )));
            }
            Some(Ok(Some(1)))
        }
        ("java/security/Provider", "clear")
        | ("java/util/Properties", "clear")
        | ("java/util/Hashtable", "clear")
        | ("java/util/Map", "clear")
        | ("java/util/HashMap", "clear")
        | ("java/util/LinkedHashMap", "clear")
        | ("java/util/TreeMap", "clear")
        | ("java/util/IdentityHashMap", "clear")
        | ("java/util/concurrent/ConcurrentHashMap", "clear") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.clear();
            }
            Some(Ok(None))
        }
        ("java/util/List", "add")
        | ("java/util/ArrayList", "add")
        | ("java/util/Vector", "add")
        | ("java/util/Set", "add")
        | ("java/util/HashSet", "add")
        | ("java/util/Collection", "add")
        | ("java/util/concurrent/ConcurrentLinkedQueue", "add") => {
            let this_id = ctx.this();
            let item_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                fields.insert(format!("elem_{}", size), item_id);
                fields.insert("_size".to_string(), size + 1);
            }
            Some(Ok(Some(1)))
        }
        ("java/util/ArrayDeque", "<init>") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("_size".to_string(), 0);
            }
            Some(Ok(None))
        }
        ("java/util/ArrayDeque", "add")
        | ("java/util/ArrayDeque", "addLast")
        | ("java/util/ArrayDeque", "offer")
        | ("java/util/ArrayDeque", "offerLast") => {
            let this_id = ctx.this();
            let item_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                fields.insert(format!("elem_{}", size), item_id);
                fields.insert("_size".to_string(), size + 1);
            }
            Some(Ok(Some(1)))
        }
        ("java/util/ArrayDeque", "offerFirst") => {
            let this_id = ctx.this();
            let val_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in (0..size).rev() {
                    if let Some(&e) = fields.get(&format!("elem_{}", i)) {
                        fields.insert(format!("elem_{}", i + 1), e);
                    }
                }
                fields.insert("elem_0".to_string(), val_id);
                fields.insert("_size".to_string(), size + 1);
            }
            Some(Ok(Some(1)))
        }
        ("java/util/ArrayDeque", "remove")
        | ("java/util/ArrayDeque", "removeFirst")
        | ("java/util/ArrayDeque", "poll")
        | ("java/util/ArrayDeque", "pollFirst")
        | ("java/util/ArrayDeque", "pop") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                if size > 0 {
                    let val = fields.remove("elem_0").unwrap_or(0);
                    for i in 1..size {
                        if let Some(&e) = fields.get(&format!("elem_{}", i)) {
                            fields.insert(format!("elem_{}", i - 1), e);
                        }
                    }
                    fields.remove(&format!("elem_{}", size - 1));
                    fields.insert("_size".to_string(), size - 1);
                    return Some(Ok(Some(val as u64)));
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/util/ArrayDeque", "removeLast") | ("java/util/ArrayDeque", "pollLast") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                if size > 0 {
                    let val = fields.remove(&format!("elem_{}", size - 1)).unwrap_or(0);
                    fields.insert("_size".to_string(), size - 1);
                    return Some(Ok(Some(val as u64)));
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/util/ArrayDeque", "peek")
        | ("java/util/ArrayDeque", "peekFirst")
        | ("java/util/ArrayDeque", "getFirst")
        | ("java/util/ArrayDeque", "element") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if fields.get("_size").copied().unwrap_or(0) > 0 {
                    return Some(Ok(Some(fields.get("elem_0").copied().unwrap_or(0) as u64)));
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/util/ArrayDeque", "peekLast") | ("java/util/ArrayDeque", "getLast") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                if size > 0 {
                    return Some(Ok(Some(
                        fields.get(&format!("elem_{}", size - 1)).copied().unwrap_or(0) as u64,
                    )));
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/util/ArrayDeque", "size") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                return Some(Ok(Some(fields.get("_size").copied().unwrap_or(0) as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/util/List", "addAll")
        | ("java/util/ArrayList", "addAll")
        | ("java/util/Vector", "addAll")
        | ("java/util/Set", "addAll")
        | ("java/util/HashSet", "addAll")
        | ("java/util/Collection", "addAll") => {
            let this_id = ctx.this();
            let coll_id = ctx.arg(1);
            let mut items_to_add = Vec::new();
            let mut use_iterator = coll_id != 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(coll_id) {
                if fields.contains_key("_size") {
                    let size = fields.get("_size").copied().unwrap_or(0);
                    for i in 0..size {
                        if let Some(&val) = fields.get(&format!("elem_{}", i)) {
                            items_to_add.push(val);
                        }
                    }
                    use_iterator = false;
                }
            } else if let Some(DalvikObject::Array {
                data: ArrayData::Object(obj_ids),
                ..
            }) = ctx.vm.heap.get(coll_id)
            {
                items_to_add.extend(obj_ids.iter().copied());
                use_iterator = false;
            }
            if use_iterator {
                let coll_class = match ctx.vm.heap.get(coll_id) {
                    Some(DalvikObject::Instance { class_name, .. }) => class_name.clone(),
                    _ => String::new(),
                };
                let clean_class = coll_class.trim_matches(['L', ';']).to_string();
                let iter_id = match invoke_instance_method(ctx.vm, coll_id, "iterator", &[]) {
                    Ok(id) => id as u32,
                    Err(_) => match invoke_native(
                        ctx.vm,
                        &clean_class,
                        "iterator",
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
                    Some(DalvikObject::Instance { class_name, .. }) => class_name.clone(),
                    _ => String::new(),
                };
                let iter_clean = iter_class.trim_matches(['L', ';']).to_string();
                loop {
                    let has_next = match invoke_instance_method(ctx.vm, iter_id, "hasNext", &[]) {
                        Ok(v) => v,
                        Err(_) => match invoke_native(
                            ctx.vm,
                            &iter_clean,
                            "hasNext",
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
                    let next_val = match invoke_instance_method(ctx.vm, iter_id, "next", &[]) {
                        Ok(v) => v,
                        Err(_) => match invoke_native(
                            ctx.vm,
                            &iter_clean,
                            "next",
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
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let mut size = fields.get("_size").copied().unwrap_or(0);
                for val in items_to_add {
                    fields.insert(format!("elem_{}", size), val);
                    size += 1;
                }
                fields.insert("_size".to_string(), size);
            }
            Some(Ok(Some(1)))
        }
        ("java/util/List", "get")
        | ("java/util/ArrayList", "get")
        | ("java/util/Vector", "get") => {
            let this_id = ctx.this();
            let idx = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let val = fields.get(&format!("elem_{}", idx)).copied().unwrap_or(0);
                return Some(Ok(Some(val as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/util/List", "contains")
        | ("java/util/ArrayList", "contains")
        | ("java/util/Vector", "contains")
        | ("java/util/Set", "contains")
        | ("java/util/HashSet", "contains")
        | ("java/util/Collection", "contains") => {
            let this_id = ctx.this();
            let target_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in 0..size {
                    if let Some(&val) = fields.get(&format!("elem_{}", i)) {
                        if objects_equal(ctx.vm, val, target_id) {
                            return Some(Ok(Some(1)));
                        }
                    }
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/util/List", "size")
        | ("java/util/ArrayList", "size")
        | ("java/util/Vector", "size")
        | ("java/util/Set", "size")
        | ("java/util/HashSet", "size")
        | ("java/util/Collection", "size")
        | ("java/util/concurrent/ConcurrentLinkedQueue", "size") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                return Some(Ok(Some(size as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/util/ArrayList", "remove") => {
            let this_id = ctx.this();
            let index = ctx.arg(1) as usize;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0) as usize;
                if index < size {
                    let removed = fields.get(&format!("elem_{}", index)).copied().unwrap_or(0);
                    for i in index..size - 1 {
                        let next = fields.get(&format!("elem_{}", i + 1)).copied().unwrap_or(0);
                        fields.insert(format!("elem_{}", i), next);
                    }
                    fields.remove(&format!("elem_{}", size - 1));
                    fields.insert("_size".to_string(), (size - 1) as u32);
                    return Some(Ok(Some(removed as u64)));
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/util/List", "isEmpty")
        | ("java/util/ArrayList", "isEmpty")
        | ("java/util/Vector", "isEmpty")
        | ("java/util/Set", "isEmpty")
        | ("java/util/HashSet", "isEmpty")
        | ("java/util/Collection", "isEmpty")
        | ("java/util/concurrent/ConcurrentLinkedQueue", "isEmpty") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                return Some(Ok(Some(if size == 0 { 1 } else { 0 })));
            }
            Some(Ok(Some(1)))
        }
        ("java/util/List", "clear")
        | ("java/util/ArrayList", "clear")
        | ("java/util/Vector", "clear")
        | ("java/util/Set", "clear")
        | ("java/util/HashSet", "clear")
        | ("java/util/Collection", "clear") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.clear();
            }
            Some(Ok(None))
        }
        ("java/util/List", "toArray")
        | ("java/util/ArrayList", "toArray")
        | ("java/util/Collection", "toArray") => {
            let this_id = ctx.this();
            let mut items = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in 0..size {
                    let val = fields.get(&format!("elem_{}", i)).copied().unwrap_or(0);
                    items.push(val);
                }
            }
            if ctx.args.len() > 1 && ctx.args[1] != 0 {
                let arr_id = ctx.args[1];
                let (arr_len, elem_type) = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array {
                        data: ArrayData::Object(obj_ids),
                        element_type,
                    }) => (obj_ids.len(), element_type.clone()),
                    _ => (0, "Ljava/lang/Object;".to_string()),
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
                    element_type: "Ljava/lang/Object;".to_string(),
                    data: ArrayData::Object(items),
                });
                Some(Ok(Some(arr_id as u64)))
            }
        }
        ("java/util/List", "iterator")
        | ("java/util/ArrayList", "iterator")
        | ("java/util/Set", "iterator")
        | ("java/util/HashSet", "iterator")
        | ("java/util/Collection", "iterator")
        | ("java/util/concurrent/ConcurrentLinkedQueue", "iterator") => {
            let this_id = ctx.this();
            let mut iter_fields = std::collections::HashMap::new();
            iter_fields.insert("target".to_string(), this_id);
            iter_fields.insert("cursor".to_string(), 0);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/Iterator;".to_string(),
                fields: iter_fields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/List", "forEach")
        | ("java/util/ArrayList", "forEach")
        | ("java/util/Set", "forEach")
        | ("java/util/Collection", "forEach")
        | ("java/lang/Iterable", "forEach") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            let mut items = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in 0..size {
                    if let Some(&val) = fields.get(&format!("elem_{}", i)) {
                        items.push(val);
                    }
                }
            }
            for item in items {
                if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, "accept", &[item]) {
                    return Some(Err(e));
                }
            }
            Some(Ok(None))
        }
        ("java/util/Iterator", "hasNext") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let target_id = fields.get("target").copied().unwrap_or(0);
                let cursor = fields.get("cursor").copied().unwrap_or(0);
                if let Some(DalvikObject::Instance {
                    fields: target_fields,
                    ..
                }) = ctx.vm.heap.get(target_id)
                {
                    let size = target_fields.get("_size").copied().unwrap_or(0);
                    return Some(Ok(Some(if cursor < size { 1 } else { 0 })));
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/util/Iterator", "next") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let target_id = fields.get("target").copied().unwrap_or(0);
                let cursor = fields.get("cursor").copied().unwrap_or(0);
                fields.insert("cursor".to_string(), cursor + 1);
                if let Some(DalvikObject::Instance {
                    fields: target_fields,
                    ..
                }) = ctx.vm.heap.get(target_id)
                {
                    let val = target_fields
                        .get(&format!("elem_{}", cursor))
                        .copied()
                        .unwrap_or(0);
                    return Some(Ok(Some(val as u64)));
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/util/Collection", "stream")
        | ("java/util/List", "stream")
        | ("java/util/Set", "stream")
        | ("java/util/ArrayList", "stream")
        | ("java/util/HashSet", "stream") => {
            let this_id = ctx.this();
            let mut elems = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                for i in 0..size {
                    if let Some(&eid) = fields.get(&format!("elem_{}", i)) {
                        elems.push(eid);
                    }
                }
            }
            let id = ctx
                .vm
                .heap
                .alloc(DalvikObject::Native(NativeResource::Stream(elems)));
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
        ("java/util/stream/Collectors", "toList") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/stream/Collectors$ToList;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/stream/Collectors", "toSet") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/stream/Collectors$ToSet;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/stream/Collectors", "toMap") => {
            let key_fn = ctx.this();
            let val_fn = ctx.arg(1);
            let mut fields = std::collections::HashMap::new();
            fields.insert("keyFn".to_string(), key_fn);
            fields.insert("valFn".to_string(), val_fn);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/stream/Collectors$ToMap;".to_string(),
                fields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/function/Function", "identity") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/function/Function$Identity;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/stream/Stream", "collect") => {
            let this_id = ctx.this();
            let collector_id = ctx.arg(1);
            let elems = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::Stream(e))) => e.clone(),
                _ => Vec::new(),
            };
            let collector_class = match ctx.vm.heap.get(collector_id) {
                Some(DalvikObject::Instance { class_name, .. }) => class_name.clone(),
                _ => String::new(),
            };
            if collector_class == "Ljava/util/stream/Collectors$ToList;" {
                let mut fields = std::collections::HashMap::new();
                for (i, eid) in elems.iter().enumerate() {
                    fields.insert(format!("elem_{}", i), *eid);
                }
                fields.insert("_size".to_string(), elems.len() as u32);
                let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: "Ljava/util/ArrayList;".to_string(),
                    fields,
                });
                return Some(Ok(Some(id as u64)));
            }
            if collector_class == "Ljava/util/stream/Collectors$ToMap;" {
                let (key_fn, val_fn) = match ctx.vm.heap.get(collector_id) {
                    Some(DalvikObject::Instance { fields, .. }) => (
                        fields.get("keyFn").copied().unwrap_or(0),
                        fields.get("valFn").copied().unwrap_or(0),
                    ),
                    _ => (0, 0),
                };
                let mut fields = std::collections::HashMap::new();
                let mut size = 0u32;
                for eid in elems {
                    let k = match invoke_instance_method(ctx.vm, key_fn, "apply", &[eid]) {
                        Ok(r) => r as u32,
                        Err(e) => return Some(Err(e)),
                    };
                    let v = match invoke_instance_method(ctx.vm, val_fn, "apply", &[eid]) {
                        Ok(r) => r as u32,
                        Err(e) => return Some(Err(e)),
                    };
                    fields.insert(format!("key_{}", size), k);
                    fields.insert(format!("val_{}", size), v);
                    size += 1;
                }
                fields.insert("_size".to_string(), size);
                let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: "Ljava/util/HashMap;".to_string(),
                    fields,
                });
                return Some(Ok(Some(id as u64)));
            }
            let mut fields = std::collections::HashMap::new();
            for (i, eid) in elems.iter().enumerate() {
                fields.insert(format!("elem_{}", i), *eid);
            }
            fields.insert("_size".to_string(), elems.len() as u32);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/HashSet;".to_string(),
                fields,
            });
            Some(Ok(Some(id as u64)))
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
                let mut fields = std::collections::HashMap::new();
                fields.insert("value".to_string(), val);
                let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: "Ljava/lang/Integer;".to_string(),
                    fields,
                });
                elems.push(id);
            }
            let id = ctx
                .vm
                .heap
                .alloc(DalvikObject::Native(NativeResource::Stream(elems)));
            Some(Ok(Some(id as u64)))
        }
        ("java/util/Collections", "nCopies") => {
            let n = ctx.this() as usize;
            let obj_id = ctx.arg(1);
            let mut fields = std::collections::HashMap::new();
            for i in 0..n {
                fields.insert(format!("elem_{}", i), obj_id);
            }
            fields.insert("_size".to_string(), n as u32);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/ArrayList;".to_string(),
                fields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/Collections", "newSetFromMap") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/HashSet;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/Collections", "sort") => Some(Ok(None)),
        ("java/util/Arrays", "asList") => {
            let arr_id = ctx.this();
            let mut fields = std::collections::HashMap::new();
            if let Some(DalvikObject::Array {
                data: ArrayData::Object(obj_ids),
                ..
            }) = ctx.vm.heap.get(arr_id)
            {
                let ids = obj_ids.clone();
                for (i, val) in ids.into_iter().enumerate() {
                    fields.insert(format!("elem_{}", i), val);
                }
                fields.insert("_size".to_string(), obj_ids.len() as u32);
            }
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/ArrayList;".to_string(),
                fields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/Arrays", "equals") => {
            let a_id = ctx.this();
            let b_id = ctx.arg(1);
            if a_id == b_id {
                return Some(Ok(Some(1)));
            }
            let eq = match (ctx.vm.heap.get(a_id), ctx.vm.heap.get(b_id)) {
                (
                    Some(DalvikObject::Array { data: d1, .. }),
                    Some(DalvikObject::Array { data: d2, .. }),
                ) => match (d1, d2) {
                    (ArrayData::Byte(b1), ArrayData::Byte(b2)) => b1 == b2,
                    (ArrayData::Int(i1), ArrayData::Int(i2)) => i1 == i2,
                    (ArrayData::Object(o1), ArrayData::Object(o2)) => o1 == o2,
                    _ => false,
                },
                _ => false,
            };
            Some(Ok(Some(if eq { 1 } else { 0 })))
        }
        ("java/util/Arrays", "copyOf") => {
            let src_id = ctx.this();
            let new_len = ctx.arg(1) as usize;
            let new_arr = match ctx.vm.heap.get(src_id) {
                Some(DalvikObject::Array { element_type, data }) => {
                    let elem_type = element_type.clone();
                    let new_data = match data {
                        ArrayData::Byte(v) => {
                            let mut n = v.clone();
                            n.resize(new_len, 0);
                            ArrayData::Byte(n)
                        }
                        ArrayData::Int(v) => {
                            let mut n = v.clone();
                            n.resize(new_len, 0);
                            ArrayData::Int(n)
                        }
                        ArrayData::Object(v) => {
                            let mut n = v.clone();
                            n.resize(new_len, 0);
                            ArrayData::Object(n)
                        }
                        other => other.clone(),
                    };
                    Some(DalvikObject::Array {
                        element_type: elem_type,
                        data: new_data,
                    })
                }
                _ => None,
            };
            if let Some(arr) = new_arr {
                let id = ctx.vm.heap.alloc(arr);
                Some(Ok(Some(id as u64)))
            } else {
                Some(Ok(Some(0)))
            }
        }
        ("java/util/Arrays", "fill") => {
            let arr_id = ctx.this();
            let val = ctx.arg(1);
            if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get_mut(arr_id) {
                match data {
                    ArrayData::Byte(b) => b.fill(val as i8),
                    ArrayData::Int(i) => i.fill(val as i32),
                    ArrayData::Object(o) => o.fill(val),
                    _ => {}
                }
            }
            Some(Ok(None))
        }
        ("java/util/Arrays", "sort") => Some(Ok(None)),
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
            let mut f = std::collections::HashMap::new();
            f.insert("language".to_string(), lang_id);
            f.insert("country".to_string(), country_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/Locale;".to_string(),
                fields: f,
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
        ("java/util/Locale", "toString") => {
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
            let mut prop_fields = std::collections::HashMap::new();

            if let Some(cp) = ctx.vm.properties.get("java.class.path").cloned() {
                for entry in cp.split([';', ':']).filter(|s| !s.is_empty()) {
                    if let Ok(file) = std::fs::File::open(entry) {
                        if let Ok(mut archive) = ::zip::ZipArchive::new(file) {
                            if let Ok(mut zf) = archive.by_name(&rel_path) {
                                use std::io::Read;
                                let mut text = String::new();
                                if zf.read_to_string(&mut text).is_ok() {
                                    let mut full_line = String::new();
                                    for raw_line in text.lines() {
                                        let trimmed = raw_line.trim_start();
                                        if trimmed.is_empty()
                                            || trimmed.starts_with('#')
                                            || trimmed.starts_with('!')
                                        {
                                            continue;
                                        }
                                        let clean_trimmed =
                                            if let Some(stripped) = trimmed.strip_prefix('\\') {
                                                stripped.trim_start()
                                            } else {
                                                trimmed
                                            };
                                        if let Some(rest) = clean_trimmed.strip_suffix('\\') {
                                            full_line.push_str(rest.trim_end());
                                            full_line.push('\n');
                                            continue;
                                        }
                                        full_line.push_str(clean_trimmed);
                                        if let Some((k, v)) = full_line.split_once('=') {
                                            let v_unescaped = v
                                                .trim()
                                                .replace("\\n", "\n")
                                                .replace("\\t", "\t");
                                            let v_id = ctx.vm.heap.alloc_string(&v_unescaped);
                                            prop_fields.insert(k.trim().to_string(), v_id);
                                        }
                                        full_line.clear();
                                    }
                                }
                            }
                        }
                    }
                }
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/ResourceBundle;".to_string(),
                fields: prop_fields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/ResourceBundle", "getString")
        | ("java/util/ResourceBundle", "getObject") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            let key = ctx.vm.heap.get_string(key_id).unwrap_or("").to_string();
            let mut val_id = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&id) = fields.get(&key) {
                    val_id = id;
                }
            }
            if val_id == 0 {
                val_id = ctx.vm.heap.alloc_string(&key);
            }
            Some(Ok(Some(val_id as u64)))
        }
        ("java/util/ResourceBundle", "getKeys") => {
            let this_id = ctx.this();
            let mut keys: Vec<String> = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.keys().cloned().collect(),
                _ => Vec::new(),
            };
            keys.sort();
            let key_ids: Vec<u32> = keys.iter().map(|k| ctx.vm.heap.alloc_string(k)).collect();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "Ljava/lang/String;".to_string(),
                data: ArrayData::Object(key_ids),
            });
            let mut enum_fields = std::collections::HashMap::new();
            enum_fields.insert("elements".to_string(), arr_id);
            enum_fields.insert("cursor".to_string(), 0);
            let enum_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/ResourceBundle$KeyEnumeration;".to_string(),
                fields: enum_fields,
            });
            Some(Ok(Some(enum_id as u64)))
        }
        _ => None,
    }
}
