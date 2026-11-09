use crate::vm::{ArrayData, DalvikObject, Vm};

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
        ("java/util/zip/ZipEntry", "getName")
            if sig.map(|s| s == "()Ljava/lang/String;").unwrap_or(true) =>
        {
            Some(fast_zip_entry_get_name)
        }
        (c, "hasMoreElements")
            if c.ends_with("Enumeration") && sig.map(|s| s == "()Z").unwrap_or(true) =>
        {
            Some(fast_enumeration_has_more_elements)
        }
        (c, "nextElement")
            if c.ends_with("Enumeration") && sig.map(|s| s.starts_with("()L")).unwrap_or(true) =>
        {
            Some(fast_enumeration_next_element)
        }
        _ => None,
    }
}

fn fast_string_length(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let len = vm.heap.get_string(this_id).map(|s| s.len()).unwrap_or(0);
    Ok(Some(len as u64))
}

fn fast_string_char_at(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let idx = args.get(1).copied().unwrap_or(0) as usize;
    let s = vm.heap.get_string(this_id).unwrap_or("");
    let ch = if s.is_ascii() {
        s.as_bytes().get(idx).copied().unwrap_or(0) as u32
    } else {
        s.chars().nth(idx).unwrap_or('\0') as u32
    };
    Ok(Some(ch as u64))
}

fn fast_string_code_point_at(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let idx = args.get(1).copied().unwrap_or(0) as usize;
    let cp = vm
        .heap
        .get_string(this_id)
        .and_then(|s| s.chars().nth(idx))
        .map(|c| c as u32)
        .unwrap_or(0);
    Ok(Some(cp as u64))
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
    let class_str = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, .. }) => class_name.clone(),
        Some(DalvikObject::String(_)) => "Ljava/lang/String;".to_string(),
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
    Ok(Some(a.abs() as u32 as u64))
}

fn fast_arrays_equals(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    if a_id == b_id {
        return Ok(Some(1));
    }
    if a_id == 0 || b_id == 0 {
        return Ok(Some(0));
    }
    let eq = match (vm.heap.get(a_id), vm.heap.get(b_id)) {
        (
            Some(DalvikObject::Array { data: d1, .. }),
            Some(DalvikObject::Array { data: d2, .. }),
        ) => match (d1, d2) {
            (ArrayData::Byte(b1), ArrayData::Byte(b2)) => b1 == b2,
            (ArrayData::Char(c1), ArrayData::Char(c2)) => c1 == c2,
            (ArrayData::Int(i1), ArrayData::Int(i2)) => i1 == i2,
            (ArrayData::Long(l1), ArrayData::Long(l2)) => l1 == l2,
            (ArrayData::Boolean(b1), ArrayData::Boolean(b2)) => b1 == b2,
            (ArrayData::Short(s1), ArrayData::Short(s2)) => s1 == s2,
            (ArrayData::Char(c1), ArrayData::Short(s2)) => {
                c1.len() == s2.len() && c1.iter().zip(s2.iter()).all(|(&c, &s)| c == s as u16)
            }
            (ArrayData::Short(s1), ArrayData::Char(c2)) => {
                s1.len() == c2.len() && s1.iter().zip(c2.iter()).all(|(&s, &c)| s as u16 == c)
            }
            (ArrayData::Float(f1), ArrayData::Float(f2)) => f1 == f2,
            (ArrayData::Double(d1), ArrayData::Double(d2)) => d1 == d2,
            (ArrayData::Object(o1), ArrayData::Object(o2)) => {
                o1.len() == o2.len()
                    && o1.iter().zip(o2.iter()).all(|(&x, &y)| x == y || crate::native::common::objects_equal(vm, x, y))
            }
            _ => false,
        },
        _ => false,
    };
    Ok(Some(if eq { 1 } else { 0 }))
}

fn fast_system_arraycopy(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let src_id = args.first().copied().unwrap_or(0);
    let src_pos = args.get(1).copied().unwrap_or(0) as usize;
    let dst_id = args.get(2).copied().unwrap_or(0);
    let dst_pos = args.get(3).copied().unwrap_or(0) as usize;
    let length = args.get(4).copied().unwrap_or(0) as usize;

    vm.heap.arraycopy(src_id, src_pos, dst_id, dst_pos, length)?;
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

fn fast_zip_entry_get_name(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        let name_id = fields.get("name").copied().unwrap_or(0);
        return Ok(Some(name_id as u64));
    }
    Ok(Some(0))
}

fn fast_enumeration_has_more_elements(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        let arr_id = fields.get("elements").copied().unwrap_or(0);
        let cursor = fields.get("cursor").copied().unwrap_or(0) as usize;
        if let Some(DalvikObject::Array {
            data: ArrayData::Object(elems),
            ..
        }) = vm.heap.get(arr_id)
        {
            return Ok(Some(if cursor < elems.len() { 1 } else { 0 }));
        }
    }
    Ok(Some(0))
}

fn fast_enumeration_next_element(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        let arr_id = fields.get("elements").copied().unwrap_or(0);
        let cursor = fields.get("cursor").copied().unwrap_or(0) as usize;
        if let Some(DalvikObject::Array {
            data: ArrayData::Object(elems),
            ..
        }) = vm.heap.get(arr_id)
        {
            if cursor < elems.len() {
                let elem = elems[cursor];
                if let Some(DalvikObject::Instance { fields: f2, .. }) = vm.heap.get_mut(this_id) {
                    if let Some(c) = f2.get_mut("cursor") {
                        *c = (cursor + 1) as u32;
                    } else {
                        f2.insert("cursor".to_string(), (cursor + 1) as u32);
                    }
                }
                return Ok(Some(elem as u64));
            }
        }
    }
    Ok(Some(0))
}
