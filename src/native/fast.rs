use crate::vm::{DalvikObject, Vm};

pub type FastNativeFn = fn(&mut Vm, &[u32]) -> Result<Option<u64>, String>;

pub fn find_fast_native(clean_class: &str, method_name: &str, _sig: Option<&str>) -> Option<FastNativeFn> {
    match (clean_class, method_name) {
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
