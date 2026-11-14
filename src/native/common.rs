use crate::vm::{ArrayData, DalvikObject, Heap, NativeResource, Vm};

#[inline]
pub fn clean_class_name(s: &str) -> &str {
    let s = s.strip_prefix('L').unwrap_or(s);
    s.strip_suffix(';').unwrap_or(s)
}

pub fn get_file_path(vm: &Vm, this_id: u32) -> Option<String> {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        if let Some(&path_id) = fields.get("path") {
            return vm.heap.get_string(path_id).map(|s| s.to_string());
        }
    }
    None
}

pub fn get_file_path_id(vm: &Vm, this_id: u32) -> Option<u32> {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        if let Some(&path_id) = fields.get("path") {
            return Some(path_id);
        }
    }
    None
}

pub fn map_key_index(vm: &Vm, this_id: u32, key_id: u32) -> Option<u32> {
    if let Some(map) = vm.native_maps.get(&this_id) {
        for (idx, &(k, _)) in map.entries.iter().enumerate() {
            if objects_equal(vm, k, key_id) {
                return Some(idx as u32);
            }
        }
        return None;
    }
    if let Some(DalvikObject::Instance { class_name, fields }) = vm.heap.get(this_id) {
        let is_identity = class_name.contains("IdentityHashMap");
        let size = fields.get("_size").copied().unwrap_or(0);
        for i in 0..size {
            if is_identity {
                if fields.get(&format!("key_{}", i)).copied() == Some(key_id) {
                    return Some(i);
                }
            } else if fields.get(&format!("key_{}", i)).map_or(false, |&k| objects_equal(vm, k, key_id)) {
                return Some(i);
            }
        }
    }
    None
}

pub fn format_arg(vm: &Vm, shorty: &str, args: &[u32]) -> String {
    let param_type = shorty.chars().nth(1).unwrap_or('L');
    match param_type {
        'Z' => {
            if args.first().copied().unwrap_or(0) != 0 {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        'B' | 'S' | 'I' => (args.first().copied().unwrap_or(0) as i32).to_string(),
        'J' => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = (low | (high << 32)) as i64;
            val.to_string()
        }
        'F' => {
            let bits = args.first().copied().unwrap_or(0);
            f32::from_bits(bits).to_string()
        }
        'D' => {
            let low = args.first().copied().unwrap_or(0) as u64;
            let high = args.get(1).copied().unwrap_or(0) as u64;
            let val = f64::from_bits(low | (high << 32));
            val.to_string()
        }
        'C' => {
            let code = args.first().copied().unwrap_or(0);
            char::from_u32(code).unwrap_or('?').to_string()
        }
        'L' => {
            let id = args.first().copied().unwrap_or(0);
            if id == 0 {
                "null".to_string()
            } else {
                match vm.heap.get(id) {
                    Some(DalvikObject::String(s)) => s.clone(),
                    Some(DalvikObject::Instance { class_name, .. }) => {
                        format!("{}@{:x}", class_name, id)
                    }
                    Some(DalvikObject::Array { element_type, data }) if element_type == "C" || element_type == "[C" => {
                        match data {
                            ArrayData::Char(chars) => chars
                                .iter()
                                .map(|&c| char::from_u32(c as u32).unwrap_or('?'))
                                .collect(),
                            ArrayData::Short(s) => s
                                .iter()
                                .map(|&c| char::from_u32((c as u16) as u32).unwrap_or('?'))
                                .collect(),
                            _ => "".to_string(),
                        }
                    }
                    Some(DalvikObject::Array { element_type, data }) => {
                        format!("[{}@{:x} (len={})", element_type, id, data.len())
                    }
                    Some(DalvikObject::Class(name)) => format!("class {}", name),
                    Some(DalvikObject::Native(NativeResource::Hasher(algo, _))) => {
                        format!("MessageDigest<{}>@{:x}", algo, id)
                    }
                    Some(DalvikObject::Native(NativeResource::Buffer(b))) => {
                        format!("NativeBuffer(len={})@{:x}", b.len(), id)
                    }
                    Some(DalvikObject::Native(NativeResource::Stream(s))) => {
                        format!("Stream(len={})@{:x}", s.len(), id)
                    }
                    Some(DalvikObject::Native(NativeResource::IntStream(s))) => {
                        format!("IntStream(len={})@{:x}", s.len(), id)
                    }
                    Some(DalvikObject::Native(NativeResource::LongStream(s))) => {
                        format!("LongStream(len={})@{:x}", s.len(), id)
                    }
                    Some(DalvikObject::Native(NativeResource::Crc32(_))) => {
                        format!("CRC32@{:x}", id)
                    }
                    Some(DalvikObject::Native(NativeResource::Deflater(_))) => {
                        format!("Deflater@{:x}", id)
                    }
                    Some(DalvikObject::Native(NativeResource::Inflater(_))) => {
                        format!("Inflater@{:x}", id)
                    }
                    None => "null".to_string(),
                }
            }
        }
        _ => "".to_string(),
    }
}

pub fn to_i8_vec(u: &[u8]) -> Vec<i8> {
    u.iter().map(|&b| b as i8).collect()
}

pub fn to_u8_vec(i: &[i8]) -> Vec<u8> {
    i.iter().map(|&b| b as u8).collect()
}

pub fn objects_equal(vm: &Vm, a: u32, b: u32) -> bool {
    objects_equal_heap(&vm.heap, a, b)
}

pub fn arrays_equal(vm: &Vm, a_id: u32, b_id: u32) -> bool {
    if a_id == b_id {
        return true;
    }
    if a_id == 0 || b_id == 0 {
        return false;
    }
    match (vm.heap.get(a_id), vm.heap.get(b_id)) {
        (Some(DalvikObject::Array { data: d1, .. }), Some(DalvikObject::Array { data: d2, .. })) => match (d1, d2) {
            (ArrayData::Byte(b1), ArrayData::Byte(b2)) => b1 == b2,
            (ArrayData::Char(c1), ArrayData::Char(c2)) => c1 == c2,
            (ArrayData::Int(i1), ArrayData::Int(i2)) => i1 == i2,
            (ArrayData::Long(l1), ArrayData::Long(l2)) => l1 == l2,
            (ArrayData::Boolean(b1), ArrayData::Boolean(b2)) => b1 == b2,
            (ArrayData::Short(s1), ArrayData::Short(s2)) => s1 == s2,
            (ArrayData::Char(c1), ArrayData::Short(s2)) => c1.len() == s2.len() && c1.iter().zip(s2.iter()).all(|(&c, &s)| c == s as u16),
            (ArrayData::Short(s1), ArrayData::Char(c2)) => s1.len() == c2.len() && s1.iter().zip(c2.iter()).all(|(&s, &c)| s as u16 == c),
            (ArrayData::Float(f1), ArrayData::Float(f2)) => f1 == f2,
            (ArrayData::Double(d1), ArrayData::Double(d2)) => d1 == d2,
            (ArrayData::Object(o1), ArrayData::Object(o2)) => o1.len() == o2.len() && o1.iter().zip(o2.iter()).all(|(&x, &y)| x == y || objects_equal(vm, x, y)),
            _ => false,
        },
        _ => false,
    }
}

pub fn objects_equal_heap(heap: &Heap, a: u32, b: u32) -> bool {
    objects_equal_depth(heap, a, b, 0)
}

fn objects_equal_depth(heap: &Heap, a: u32, b: u32, depth: usize) -> bool {
    if a == b {
        return true;
    }
    if a == 0 || b == 0 || depth > 8 {
        return false;
    }
    if let (Some(s1), Some(s2)) = (heap.get_string(a), heap.get_string(b)) {
        return s1 == s2;
    }
    match (heap.get(a), heap.get(b)) {
        (Some(DalvikObject::Class(s1)), Some(DalvikObject::Class(s2))) => {
            clean_class_name(&s1).replace('.', "/") == clean_class_name(&s2).replace('.', "/")
        }
        (Some(DalvikObject::String(s1)), Some(DalvikObject::String(s2))) => s1 == s2,
        (Some(DalvikObject::String(s1)), Some(DalvikObject::Instance { fields: f2, .. })) => {
            if let Some(&n2) = f2.get("name") {
                if let Some(s2) = heap.get_string(n2) {
                    return s1.eq_ignore_ascii_case(s2);
                }
            }
            false
        }
        (Some(DalvikObject::Instance { fields: f1, .. }), Some(DalvikObject::String(s2))) => {
            if let Some(&n1) = f1.get("name") {
                if let Some(s1) = heap.get_string(n1) {
                    return s1.eq_ignore_ascii_case(s2);
                }
            }
            false
        }
        (
            Some(DalvikObject::Array { element_type: e1, data: d1 }),
            Some(DalvikObject::Array { element_type: e2, data: d2 }),
        ) => {
            let t1 = e1.trim_start_matches('[');
            let t2 = e2.trim_start_matches('[');
            if t1 != t2 || d1.len() != d2.len() {
                return false;
            }
            match (d1, d2) {
                (ArrayData::Byte(b1), ArrayData::Byte(b2)) => b1 == b2,
                (ArrayData::Char(c1), ArrayData::Char(c2)) => c1 == c2,
                (ArrayData::Short(s1), ArrayData::Short(s2)) => s1 == s2,
                (ArrayData::Int(i1), ArrayData::Int(i2)) => i1 == i2,
                (ArrayData::Long(l1), ArrayData::Long(l2)) => l1 == l2,
                (ArrayData::Float(f1), ArrayData::Float(f2)) => f1 == f2,
                (ArrayData::Double(d1), ArrayData::Double(d2)) => d1 == d2,
                (ArrayData::Boolean(b1), ArrayData::Boolean(b2)) => b1 == b2,
                (ArrayData::Object(o1), ArrayData::Object(o2)) => {
                    o1.iter().zip(o2.iter()).all(|(&x, &y)| objects_equal_depth(heap, x, y, depth + 1))
                }
                _ => false,
            }
        }
        (
            Some(DalvikObject::Instance { class_name: c1, fields: f1 }),
            Some(DalvikObject::Instance { class_name: c2, fields: f2 }),
        ) => {
            let c1_norm = clean_class_name(&c1).replace('.', "/");
            let c2_norm = clean_class_name(&c2).replace('.', "/");
            if c1_norm != c2_norm {
                return false;
            }
            if let (Some(&v1), Some(&v2)) = (f1.get("value"), f2.get("value")) {
                if v1 == v2 || objects_equal_depth(heap, v1, v2, depth + 1) {
                    return true;
                }
            }
            if let (Some(&n1), Some(&n2)) = (f1.get("name"), f2.get("name")) {
                if let (Some(s1), Some(s2)) = (heap.get_string(n1), heap.get_string(n2)) {
                    if s1.eq_ignore_ascii_case(s2) {
                        return true;
                    }
                }
            }
            let mut keys: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for k in f1.keys() {
                keys.insert(k.as_str());
            }
            for k in f2.keys() {
                keys.insert(k.as_str());
            }
            keys.into_iter().all(|k| {
                let v1 = f1.get(k).copied().unwrap_or(0);
                let v2 = f2.get(k).copied().unwrap_or(0);
                if v1 == v2 {
                    true
                } else if (k == "a" || k == "hash" || k == "hashCode" || k == "cachedHashCode")
                    && (v1 == 0 || v2 == 0 || v1 == u32::MAX || v2 == u32::MAX)
                {
                    true
                } else {
                    objects_equal_depth(heap, v1, v2, depth + 1)
                }
            })
        }
        _ => false,
    }
}

pub fn string_arg(vm: &Vm, id: u32) -> String {
    match vm.heap.get(id) {
        Some(DalvikObject::String(s)) => s.clone(),
        Some(DalvikObject::Instance { fields, .. }) => {
            if let Some(&vid) = fields.get("value") {
                vm.heap.get_string(vid).unwrap_or("").to_string()
            } else if let Some(&nid) = fields.get("name") {
                vm.heap.get_string(nid).unwrap_or("").to_string()
            } else {
                String::new()
            }
        }
        Some(DalvikObject::Array { data, .. }) => match data {
            ArrayData::Char(chars) => chars
                .iter()
                .map(|&c| char::from_u32(c as u32).unwrap_or('\u{FFFD}'))
                .collect(),
            ArrayData::Byte(bytes) => String::from_utf8_lossy(&to_u8_vec(bytes)).into_owned(),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

pub fn char_array_arg(vm: &Vm, id: u32) -> Vec<u16> {
    match vm.heap.get(id) {
        Some(DalvikObject::Array {
            data: ArrayData::Char(chars),
            ..
        }) => chars.clone(),
        _ => Vec::new(),
    }
}

pub fn object_hash(vm: &Vm, id: u32) -> u32 {
    object_hash_heap(&vm.heap, id)
}

pub fn object_hash_heap(heap: &Heap, id: u32) -> u32 {
    object_hash_depth(heap, id, 0)
}

fn object_hash_depth(heap: &Heap, id: u32, depth: usize) -> u32 {
    if id == 0 || depth > 8 {
        return 0;
    }
    if let Some(s) = heap.get_string(id) {
        return s.chars().fold(0i32, |acc, c| acc.wrapping_mul(31).wrapping_add(c as i32)) as u32;
    }
    match heap.get(id) {
        Some(DalvikObject::Class(s)) => {
            let clean = clean_class_name(s).replace('.', "/");
            clean.chars().fold(0i32, |acc, c| acc.wrapping_mul(31).wrapping_add(c as i32)) as u32
        }
        Some(DalvikObject::String(s)) => {
            s.chars().fold(0i32, |acc, c| acc.wrapping_mul(31).wrapping_add(c as i32)) as u32
        }
        Some(DalvikObject::Array { data, .. }) => match data {
            ArrayData::Byte(b) => b.iter().fold(0i32, |acc, &x| acc.wrapping_mul(31).wrapping_add(x as i32)) as u32,
            ArrayData::Char(c) => c.iter().fold(0i32, |acc, &x| acc.wrapping_mul(31).wrapping_add(x as i32)) as u32,
            ArrayData::Short(s) => s.iter().fold(0i32, |acc, &x| acc.wrapping_mul(31).wrapping_add(x as i32)) as u32,
            ArrayData::Int(i) => i.iter().fold(0i32, |acc, &x| acc.wrapping_mul(31).wrapping_add(x)) as u32,
            ArrayData::Long(l) => l.iter().fold(0i32, |acc, &x| acc.wrapping_mul(31).wrapping_add((x ^ (x >> 32)) as i32)) as u32,
            ArrayData::Float(f) => f.iter().fold(0i32, |acc, &x| acc.wrapping_mul(31).wrapping_add(x.to_bits() as i32)) as u32,
            ArrayData::Double(d) => d.iter().fold(0i32, |acc, &x| {
                let bits = x.to_bits();
                acc.wrapping_mul(31).wrapping_add((bits ^ (bits >> 32)) as i32)
            }) as u32,
            ArrayData::Boolean(b) => b.iter().fold(0i32, |acc, &x| acc.wrapping_mul(31).wrapping_add(if x != 0 { 1231 } else { 1237 })) as u32,
            ArrayData::Object(o) => {
                if depth == 0 {
                    let mut h = 1i32;
                    for &elem in o.iter().take(64) {
                        let eh = if elem != 0 {
                            object_hash_depth(heap, elem, 1) as i32
                        } else {
                            0
                        };
                        h = h.wrapping_mul(31).wrapping_add(eh);
                    }
                    h = h.wrapping_mul(31).wrapping_add(o.len() as i32);
                    h as u32
                } else {
                    let type_fold = match heap.get(id) {
                        Some(DalvikObject::Array { element_type, .. }) => element_type.chars().fold(0i32, |acc, c| acc.wrapping_mul(31).wrapping_add(c as i32)),
                        _ => 0,
                    };
                    type_fold.wrapping_mul(31).wrapping_add(o.len() as i32) as u32
                }
            }
        },
        Some(DalvikObject::Instance { class_name, fields }) => {
            let clean = clean_class_name(class_name);
            if clean == "java/lang/String" {
                if let Some(&vid) = fields.get("value") {
                    return object_hash_depth(heap, vid, depth + 1);
                }
            } else if clean == "java/lang/Integer" || clean == "java/lang/Character" || clean == "java/lang/Short" || clean == "java/lang/Byte" {
                if let Some(&v) = fields.get("value") {
                    return v;
                }
            } else if clean == "java/lang/Long" {
                if let Some(&low) = fields.get("value") {
                    let high = fields.get("value_high").copied().unwrap_or(0);
                    return low ^ high;
                }
            } else if clean == "java/lang/Boolean" {
                if let Some(&v) = fields.get("value") {
                    return if v != 0 { 1231 } else { 1237 };
                }
            }
            if let Some(&vid) = fields.get("value") {
                if vid != 0 && vid != id {
                    return object_hash_depth(heap, vid, depth + 1);
                }
            }
            if let Some(&nid) = fields.get("name") {
                if let Some(s) = heap.get_string(nid) {
                    return s.chars().fold(0i32, |acc, c| acc.wrapping_mul(31).wrapping_add(c.to_ascii_lowercase() as i32)) as u32;
                }
            }
            let mut keys: Vec<&String> = fields.keys().filter(|k| !matches!(k.as_str(), "a" | "hash" | "hashCode" | "cachedHashCode") && fields[*k] != 0).collect();
            keys.sort();
            let mut h = if depth == 0 {
                1i32
            } else {
                clean.chars().fold(0i32, |acc, c| acc.wrapping_mul(31).wrapping_add(c as i32))
            };
            for k in keys {
                h = h.wrapping_mul(31).wrapping_add(k.chars().fold(0i32, |acc, c| acc.wrapping_mul(31).wrapping_add(c as i32)));
                h = h.wrapping_mul(31).wrapping_add(field_value_hash(heap, fields[k], depth) as i32);
            }
            h as u32
        }
        _ => id,
    }
}

fn field_value_hash(heap: &Heap, v: u32, depth: usize) -> u32 {
    if v == 0 {
        return 0;
    }
    if let Some(s) = heap.get_string(v) {
        return s.chars().fold(0i32, |acc, c| acc.wrapping_mul(31).wrapping_add(c as i32)) as u32;
    }
    match heap.get(v) {
        Some(DalvikObject::Array { data, .. }) => {
            if depth == 0 {
                if let ArrayData::Object(o) = data {
                    let mut h = 1i32;
                    for &elem in o.iter().take(64) {
                        let eh = if elem != 0 {
                            object_hash_depth(heap, elem, 1) as i32
                        } else {
                            0
                        };
                        h = h.wrapping_mul(31).wrapping_add(eh);
                    }
                    h = h.wrapping_mul(31).wrapping_add(o.len() as i32);
                    return h as u32;
                }
            }
            object_hash_depth(heap, v, depth + 1)
        }
        Some(DalvikObject::Instance { .. }) => {
            if depth == 0 {
                object_hash_depth(heap, v, 1)
            } else {
                0
            }
        }
        Some(DalvikObject::Class(s)) => {
            let clean = clean_class_name(s).replace('.', "/");
            clean.chars().fold(0i32, |acc, c| acc.wrapping_mul(31).wrapping_add(c as i32)) as u32
        }
        _ => v,
    }
}
