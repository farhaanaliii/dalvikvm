use std::collections::HashMap;

use crate::native::context::NativeContext;
use crate::vm::DalvikObject;
use crate::native::common::clean_class_name;

fn float_compare(a: f32, b: f32) -> i32 {
    if a < b {
        return -1;
    }
    if a > b {
        return 1;
    }
    let a_bits = if a.is_nan() { 0x7fc00000u32 as i32 } else { a.to_bits() as i32 };
    let b_bits = if b.is_nan() { 0x7fc00000u32 as i32 } else { b.to_bits() as i32 };
    a_bits.cmp(&b_bits) as i32
}

fn double_compare(a: f64, b: f64) -> i32 {
    if a < b {
        return -1;
    }
    if a > b {
        return 1;
    }
    let a_bits = if a.is_nan() { 0x7ff8000000000000u64 as i64 } else { a.to_bits() as i64 };
    let b_bits = if b.is_nan() { 0x7ff8000000000000u64 as i64 } else { b.to_bits() as i64 };
    a_bits.cmp(&b_bits) as i32
}

fn java_float_text(s: &str) -> &str {
    let t = s.trim();
    match t.chars().last() {
        Some('f') | Some('F') | Some('d') | Some('D') => &t[..t.len() - 1],
        _ => t,
    }
}

fn parse_java_double(s: &str) -> Option<f64> {
    java_float_text(s).parse::<f64>().ok()
}

fn parse_java_float(s: &str) -> Option<f32> {
    java_float_text(s).parse::<f32>().ok()
}

fn parse_int_input(ctx: &NativeContext) -> Result<(String, u32), String> {
    let s_id = ctx.arg(0);
    if s_id == 0 {
        return Err("java.lang.NumberFormatException: Cannot parse null string".to_string());
    }
    let radix = ctx.args.get(1).copied().unwrap_or(10);
    if !(2..=36).contains(&radix) {
        return Err("java.lang.NumberFormatException: radix out of range".to_string());
    }
    Ok((ctx.vm.heap.get_string(s_id).unwrap_or("").to_string(), radix))
}

fn number_format_error(s: &str) -> String {
    format!("java.lang.NumberFormatException: For input string: \"{}\"", s)
}

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    let clean = clean_class_name(ctx.class);
    match (clean, ctx.method) {
        ("java/lang/Double", "isNaN") => {
            let val = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_bool(val.is_nan()))
        }
        ("java/lang/Double", "isInfinite") => {
            let val = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_bool(val.is_infinite()))
        }
        ("java/lang/Double", "doubleToRawLongBits") | ("java/lang/Double", "doubleToLongBits") => {
            Some(ctx.ok_val(ctx.arg_u64(0)))
        }
        ("java/lang/Double", "longBitsToDouble") => {
            Some(ctx.ok_val(ctx.arg_u64(0)))
        }
        ("java/lang/Double", "valueOf") => {
            let (low, high) = if ctx.sig.map_or(false, |s| s.starts_with("(Ljava/lang/String;")) {
                let s = ctx.vm.heap.get_string(ctx.arg(0)).unwrap_or("");
                match parse_java_double(s) {
                    Some(v) => (v.to_bits() as u32, (v.to_bits() >> 32) as u32),
                    None => return Some(Err(format!("java.lang.NumberFormatException: For input string: \"{}\"", s))),
                }
            } else {
                (ctx.arg(0), ctx.arg(1))
            };
            let mut fields = HashMap::new();
            fields.insert("value".to_string(), low);
            fields.insert("value_high".to_string(), high);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Double;".to_string(),
                fields,
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Double", "parseDouble") => {
            let s_id = ctx.arg(0);
            let s = ctx.vm.heap.get_string(s_id).unwrap_or("");
            match parse_java_double(s) {
                Some(v) => Some(ctx.ok_val(v.to_bits())),
                None => Some(Err(format!("java.lang.NumberFormatException: For input string: \"{}\"", s))),
            }
        }
        ("java/lang/Double", "toString") => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let low = fields.get("value").copied().unwrap_or(0) as u64;
                    let high = fields.get("value_high").copied().unwrap_or(0) as u64;
                    let s = crate::native::common::format_java_double(f64::from_bits(low | (high << 32)));
                    return Some(ctx.ok_string(&s));
                }
                return Some(ctx.ok_string("0.0"));
            }
            let s = crate::native::common::format_java_double(f64::from_bits(ctx.arg_u64(0)));
            Some(ctx.ok_string(&s))
        }
        ("java/lang/Double", "signum") => {
            let val = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(val.signum().to_bits()))
        }
        ("java/lang/Double", "doubleValue") => {
            let this_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let low = fields.get("value").copied().unwrap_or(0) as u64;
                let high = fields.get("value_high").copied().unwrap_or(0) as u64;
                return Some(ctx.ok_val(low | (high << 32)));
            }
            Some(ctx.ok_val(0))
        }

        ("java/lang/Float", "isNaN") => {
            let bits = ctx.arg(0);
            let val = f32::from_bits(bits);
            Some(ctx.ok_bool(val.is_nan()))
        }
        ("java/lang/Float", "isInfinite") => {
            let bits = ctx.arg(0);
            let val = f32::from_bits(bits);
            Some(ctx.ok_bool(val.is_infinite()))
        }
        ("java/lang/Float", "floatToRawIntBits") | ("java/lang/Float", "floatToIntBits") => {
            let bits = ctx.arg(0);
            Some(ctx.ok_val(bits as u64))
        }
        ("java/lang/Float", "intBitsToFloat") => {
            let bits = ctx.arg(0);
            Some(ctx.ok_val(bits as u64))
        }
        ("java/lang/Float", "valueOf") => {
            let bits = if ctx.sig.map_or(false, |s| s.starts_with("(Ljava/lang/String;")) {
                let s = ctx.vm.heap.get_string(ctx.arg(0)).unwrap_or("");
                match parse_java_float(s) {
                    Some(v) => v.to_bits(),
                    None => return Some(Err(format!("java.lang.NumberFormatException: For input string: \"{}\"", s))),
                }
            } else {
                ctx.arg(0)
            };
            let mut fields = HashMap::new();
            fields.insert("value".to_string(), bits);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Float;".to_string(),
                fields,
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Float", "parseFloat") => {
            let s_id = ctx.arg(0);
            let s = ctx.vm.heap.get_string(s_id).unwrap_or("");
            match parse_java_float(s) {
                Some(v) => Some(ctx.ok_val(v.to_bits() as u64)),
                None => Some(Err(format!("java.lang.NumberFormatException: For input string: \"{}\"", s))),
            }
        }
        ("java/lang/Float", "toString") => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let bits = fields.get("value").copied().unwrap_or(0);
                    let s = crate::native::common::format_java_float(f32::from_bits(bits));
                    return Some(ctx.ok_string(&s));
                }
                return Some(ctx.ok_string("0.0"));
            }
            let s = crate::native::common::format_java_float(f32::from_bits(ctx.arg(0)));
            Some(ctx.ok_string(&s))
        }
        ("java/lang/Float", "signum") => {
            let val = f32::from_bits(ctx.arg(0));
            Some(ctx.ok_val(val.signum().to_bits() as u64))
        }
        ("java/lang/Float", "floatValue") => {
            let this_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let bits = fields.get("value").copied().unwrap_or(0);
                return Some(ctx.ok_val(bits as u64));
            }
            Some(ctx.ok_val(0))
        }

        ("java/lang/Integer", "valueOf") => {
            let val = if ctx.sig.map_or(false, |s| s.starts_with("(Ljava/lang/String;")) {
                let (s, radix) = match parse_int_input(ctx) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
                match i32::from_str_radix(&s, radix) {
                    Ok(v) => v as u32,
                    Err(_) => return Some(Err(number_format_error(&s))),
                }
            } else {
                ctx.arg(0)
            };
            let cache_key = ("Ljava/lang/Integer;", val as u64);
            if (-128..=127).contains(&(val as i32)) {
                if let Some(&cached) = ctx.vm.heap.valueof_cache.get(&cache_key) {
                    return Some(ctx.ok_val(cached as u64));
                }
            }
            let mut fields = HashMap::new();
            fields.insert("value".to_string(), val);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Integer;".to_string(),
                fields,
            });
            if (-128..=127).contains(&(val as i32)) {
                ctx.vm.heap.valueof_cache.insert(cache_key, id);
            }
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Integer", "intValue") => {
            let this_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let val = fields.get("value").copied().unwrap_or(0);
                return Some(ctx.ok_val(val as u64));
            }
            Some(ctx.ok_val(0))
        }
        ("java/lang/Integer", "parseInt") => {
            let (s, radix) = match parse_int_input(ctx) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            match i32::from_str_radix(&s, radix) {
                Ok(val) => Some(ctx.ok_val(val as u32 as u64)),
                Err(_) => Some(Err(number_format_error(&s))),
            }
        }
        ("java/lang/Integer", "signum") => {
            let val = ctx.arg_i32(0);
            Some(ctx.ok_val(val.signum() as u32 as u64))
        }
        ("java/lang/Integer", "toHexString") => {
            let val = ctx.arg(0);
            let s = format!("{:x}", val);
            Some(ctx.ok_string(&s))
        }
        ("java/lang/Integer", "toBinaryString") => {
            let val = ctx.arg(0);
            let s = format!("{:b}", val);
            Some(ctx.ok_string(&s))
        }
        ("java/lang/Integer", "toOctalString") => {
            let val = ctx.arg(0);
            let s = format!("{:o}", val);
            Some(ctx.ok_string(&s))
        }
        ("java/lang/Integer", "numberOfLeadingZeros") => {
            let val = ctx.arg(0);
            Some(ctx.ok_val(val.leading_zeros() as u64))
        }
        ("java/lang/Integer", "numberOfTrailingZeros") => {
            let val = ctx.arg(0);
            Some(ctx.ok_val(val.trailing_zeros() as u64))
        }
        ("java/lang/Integer", "bitCount") => {
            let val = ctx.arg(0);
            Some(ctx.ok_val(val.count_ones() as u64))
        }
        ("java/lang/Integer", "highestOneBit") => {
            let val = ctx.arg(0);
            let res = if val == 0 {
                0
            } else {
                1u32 << (31 - val.leading_zeros())
            };
            Some(ctx.ok_val(res as u64))
        }
        ("java/lang/Integer", "lowestOneBit") => {
            let val = ctx.arg_i32(0);
            let res = (val & -val) as u32;
            Some(ctx.ok_val(res as u64))
        }
        ("java/lang/Integer", "rotateLeft") => {
            let val = ctx.arg(0);
            let dist = ctx.arg(1);
            Some(ctx.ok_val(val.rotate_left(dist) as u64))
        }
        ("java/lang/Integer", "rotateRight") => {
            let val = ctx.arg(0);
            let dist = ctx.arg(1);
            Some(ctx.ok_val(val.rotate_right(dist) as u64))
        }
        ("java/lang/Integer", "reverse") => {
            let val = ctx.arg(0);
            Some(ctx.ok_val(val.reverse_bits() as u64))
        }
        ("java/lang/Integer", "reverseBytes") => {
            let val = ctx.arg(0);
            Some(ctx.ok_val(val.swap_bytes() as u64))
        }
        ("java/lang/Integer", "toString") => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let val = fields.get("value").copied().unwrap_or(0) as i32;
                    return Some(ctx.ok_string(&val.to_string()));
                }
                return Some(ctx.ok_string("0"));
            }
            let val = ctx.arg_i32(0);
            Some(ctx.ok_string(&val.to_string()))
        }

        ("java/lang/Integer", "compareTo") => {
            let this_id = ctx.arg(0);
            let other_id = ctx.arg(1);
            let a = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0) as i32,
                _ => 0,
            };
            let b = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0) as i32,
                _ => 0,
            };
            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }
        ("java/lang/Integer", "compare") => {
            let a = ctx.arg_i32(0);
            let b = ctx.arg_i32(1);
            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }
        ("java/lang/Long", "compareTo") => {
            let read = |vm: &crate::vm::Vm, id: u32| -> i64 {
                match vm.heap.get(id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        let low = fields.get("value").copied().unwrap_or(0) as u64;
                        let high = fields.get("value_high").copied().unwrap_or(0) as u64;
                        (low | (high << 32)) as i64
                    }
                    _ => 0,
                }
            };
            let a = read(ctx.vm, ctx.arg(0));
            let b = read(ctx.vm, ctx.arg(1));
            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }
        ("java/lang/Long", "compare") => {
            let a = ctx.arg_u64(0) as i64;
            let b = ctx.arg_u64(2) as i64;
            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }
        ("java/lang/Byte", "compareTo") => {
            let this_id = ctx.arg(0);
            let other_id = ctx.arg(1);
            let a = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0) as u8 as i8 as i32,
                _ => 0,
            };
            let b = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0) as u8 as i8 as i32,
                _ => 0,
            };
            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }
        ("java/lang/Byte", "compare") => {
            let a = ctx.arg_i32(0);
            let b = ctx.arg_i32(1);
            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }
        ("java/lang/Short", "compareTo") => {
            let this_id = ctx.arg(0);
            let other_id = ctx.arg(1);
            let a = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0) as u16 as i16 as i32,
                _ => 0,
            };
            let b = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0) as u16 as i16 as i32,
                _ => 0,
            };
            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }
        ("java/lang/Short", "compare") => {
            let a = ctx.arg_i32(0);
            let b = ctx.arg_i32(1);
            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }
        ("java/lang/Character", "compareTo") => {
            let this_id = ctx.arg(0);
            let other_id = ctx.arg(1);
            let a = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0) as u16,
                _ => 0,
            };
            let b = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0) as u16,
                _ => 0,
            };
            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }
        ("java/lang/Character", "compare") => {
            let a = ctx.arg(0) as u16;
            let b = ctx.arg(1) as u16;
            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }
        ("java/lang/Boolean", "compareTo") => {
            let this_id = ctx.arg(0);
            let other_id = ctx.arg(1);
            let a = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0) != 0,
                _ => false,
            };
            let b = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0) != 0,
                _ => false,
            };
            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }
        ("java/lang/Boolean", "compare") => {
            let a = ctx.arg(0) != 0;
            let b = ctx.arg(1) != 0;
            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }
        ("java/lang/Float", "compareTo") => {
            let read = |vm: &crate::vm::Vm, id: u32| -> f32 {
                match vm.heap.get(id) {
                    Some(DalvikObject::Instance { fields, .. }) => f32::from_bits(fields.get("value").copied().unwrap_or(0)),
                    _ => 0.0,
                }
            };
            let a = read(ctx.vm, ctx.arg(0));
            let b = read(ctx.vm, ctx.arg(1));
            Some(ctx.ok_val((float_compare(a, b)) as u32 as u64))
        }
        ("java/lang/Float", "compare") => {
            let a = f32::from_bits(ctx.arg(0));
            let b = f32::from_bits(ctx.arg(1));
            Some(ctx.ok_val((float_compare(a, b)) as u32 as u64))
        }
        ("java/lang/Double", "compareTo") => {
            let read = |vm: &crate::vm::Vm, id: u32| -> f64 {
                match vm.heap.get(id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        let low = fields.get("value").copied().unwrap_or(0) as u64;
                        let high = fields.get("value_high").copied().unwrap_or(0) as u64;
                        f64::from_bits(low | (high << 32))
                    }
                    _ => 0.0,
                }
            };
            let a = read(ctx.vm, ctx.arg(0));
            let b = read(ctx.vm, ctx.arg(1));
            Some(ctx.ok_val((double_compare(a, b)) as u32 as u64))
        }
        ("java/lang/Double", "compare") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            let b = f64::from_bits(ctx.arg_u64(2));
            Some(ctx.ok_val((double_compare(a, b)) as u32 as u64))
        }

        ("java/lang/Long", "numberOfLeadingZeros") => {
            let val = ctx.arg_u64(0);
            Some(ctx.ok_val(val.leading_zeros() as u64))
        }
        ("java/lang/Long", "numberOfTrailingZeros") => {
            let val = ctx.arg_u64(0);
            Some(ctx.ok_val(val.trailing_zeros() as u64))
        }
        ("java/lang/Long", "bitCount") => {
            let val = ctx.arg_u64(0);
            Some(ctx.ok_val(val.count_ones() as u64))
        }
        ("java/lang/Long", "highestOneBit") => {
            let val = ctx.arg_u64(0);
            let res = if val == 0 {
                0
            } else {
                1u64 << (63 - val.leading_zeros())
            };
            Some(ctx.ok_val(res))
        }
        ("java/lang/Long", "lowestOneBit") => {
            let val = ctx.arg_u64(0) as i64;
            let res = (val & -val) as u64;
            Some(ctx.ok_val(res))
        }
        ("java/lang/Long", "rotateLeft") => {
            let val = ctx.arg_u64(0);
            let dist = ctx.arg(2);
            Some(ctx.ok_val(val.rotate_left(dist)))
        }
        ("java/lang/Long", "rotateRight") => {
            let val = ctx.arg_u64(0);
            let dist = ctx.arg(2);
            Some(ctx.ok_val(val.rotate_right(dist)))
        }
        ("java/lang/Long", "reverse") => {
            let val = ctx.arg_u64(0);
            Some(ctx.ok_val(val.reverse_bits()))
        }
        ("java/lang/Long", "reverseBytes") => {
            let val = ctx.arg_u64(0);
            Some(ctx.ok_val(val.swap_bytes()))
        }
        ("java/lang/Long", "toString") => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let low = fields.get("value").copied().unwrap_or(0) as u64;
                    let high = fields.get("value_high").copied().unwrap_or(0) as u64;
                    return Some(ctx.ok_string(&((low | (high << 32)) as i64).to_string()));
                }
                return Some(ctx.ok_string("0"));
            }
            let val = ctx.arg_u64(0) as i64;
            Some(ctx.ok_string(&val.to_string()))
        }
        ("java/lang/Long", "valueOf") => {
            let (low, high) = if ctx.sig.map_or(false, |s| s.starts_with("(Ljava/lang/String;")) {
                let (s, radix) = match parse_int_input(ctx) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
                match i64::from_str_radix(&s, radix) {
                    Ok(v) => (v as u64 as u32, (v as u64 >> 32) as u32),
                    Err(_) => return Some(Err(number_format_error(&s))),
                }
            } else {
                (ctx.arg(0), ctx.arg(1))
            };
            let bits = (low as u64) | ((high as u64) << 32);
            let cache_key = ("Ljava/lang/Long;", bits);
            if (-128..=127).contains(&(bits as i64)) {
                if let Some(&cached) = ctx.vm.heap.valueof_cache.get(&cache_key) {
                    return Some(ctx.ok_val(cached as u64));
                }
            }
            let mut fields = HashMap::new();
            fields.insert("value".to_string(), low);
            fields.insert("value_high".to_string(), high);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Long;".to_string(),
                fields,
            });
            if (-128..=127).contains(&(bits as i64)) {
                ctx.vm.heap.valueof_cache.insert(cache_key, id);
            }
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Long", "longValue") => {
            let this_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let low = fields.get("value").copied().unwrap_or(0) as u64;
                let high = fields.get("value_high").copied().unwrap_or(0) as u64;
                return Some(ctx.ok_val(low | (high << 32)));
            }
            Some(ctx.ok_val(0))
        }
        ("java/lang/Long", "parseLong") => {
            let (s, radix) = match parse_int_input(ctx) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            match i64::from_str_radix(&s, radix) {
                Ok(val) => Some(ctx.ok_val(val as u64)),
                Err(_) => Some(Err(number_format_error(&s))),
            }
        }
        ("java/lang/Long", "signum") => {
            let val = ctx.arg_u64(0) as i64;
            Some(ctx.ok_val(val.signum() as u64))
        }
        ("java/lang/Long", "toHexString") => {
            let val = ctx.arg_u64(0);
            let s = format!("{:x}", val);
            Some(ctx.ok_string(&s))
        }

        ("java/lang/Boolean", "valueOf") => {
            let val = if ctx.sig.map_or(false, |s| s.starts_with("(Ljava/lang/String;")) {
                let s = ctx.vm.heap.get_string(ctx.arg(0)).unwrap_or("");
                if s.eq_ignore_ascii_case("true") { 1 } else { 0 }
            } else if ctx.arg(0) != 0 { 1 } else { 0 };
            let cache_key = ("Ljava/lang/Boolean;", val as u64);
            if let Some(&cached) = ctx.vm.heap.valueof_cache.get(&cache_key) {
                return Some(ctx.ok_val(cached as u64));
            }
            let mut fields = HashMap::new();
            fields.insert("value".to_string(), val);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Boolean;".to_string(),
                fields,
            });
            ctx.vm.heap.valueof_cache.insert(cache_key, id);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Boolean", "booleanValue") => {
            let this_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let val = fields.get("value").copied().unwrap_or(0);
                return Some(ctx.ok_val(val as u64));
            }
            Some(ctx.ok_val(0))
        }
        ("java/lang/Boolean", "parseBoolean") => {
            let s_id = ctx.arg(0);
            let s = ctx.vm.heap.get_string(s_id).unwrap_or("");
            let val = s.eq_ignore_ascii_case("true");
            Some(ctx.ok_bool(val))
        }
        ("java/lang/Boolean", "getBoolean") => {
            let name_id = ctx.arg(0);
            let name = ctx.vm.heap.get_string(name_id).unwrap_or("");
            let val = ctx.vm.properties.get(name)
                .map(|v| v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            Some(ctx.ok_bool(val))
        }

        ("java/lang/Byte", "valueOf") => {
            let arg0 = ctx.arg(0);
            let b = if ctx.sig.map_or(false, |s| s.starts_with("(Ljava/lang/String;")) {
                let (s, radix) = match parse_int_input(ctx) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
                match i8::from_str_radix(&s, radix) {
                    Ok(v) => v as u8 as u32,
                    Err(_) => return Some(Err(number_format_error(&s))),
                }
            } else {
                (arg0 as i8 as u8) as u32
            };
            let cache_key = ("Ljava/lang/Byte;", b as u64);
            if let Some(&cached) = ctx.vm.heap.valueof_cache.get(&cache_key) {
                return Some(ctx.ok_val(cached as u64));
            }
            let mut fields = HashMap::new();
            fields.insert("value".to_string(), b);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Byte;".to_string(),
                fields,
            });
            ctx.vm.heap.valueof_cache.insert(cache_key, id);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Byte", "byteValue") => {
            let this_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let val = fields.get("value").copied().unwrap_or(0);
                return Some(ctx.ok_val((val as i8 as u8) as u64));
            }
            Some(ctx.ok_val(0))
        }
        ("java/lang/Byte", "parseByte") => {
            let (s, radix) = match parse_int_input(ctx) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            match i8::from_str_radix(&s, radix) {
                Ok(val) => Some(ctx.ok_val((val as u8) as u64)),
                Err(_) => Some(Err(number_format_error(&s))),
            }
        }
        ("java/lang/Byte", "toString") => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let val = fields.get("value").copied().unwrap_or(0) as u8 as i8;
                    return Some(ctx.ok_string(&val.to_string()));
                }
                return Some(ctx.ok_string("0"));
            }
            let val = ctx.arg_i32(0) as i8;
            Some(ctx.ok_string(&val.to_string()))
        }

        ("java/lang/Short", "valueOf") => {
            let arg0 = ctx.arg(0);
            let s_val = if ctx.sig.map_or(false, |s| s.starts_with("(Ljava/lang/String;")) {
                let (s, radix) = match parse_int_input(ctx) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };
                match i16::from_str_radix(&s, radix) {
                    Ok(v) => v as u16 as u32,
                    Err(_) => return Some(Err(number_format_error(&s))),
                }
            } else {
                (arg0 as i16 as u16) as u32
            };
            let cacheable = s_val <= 127 || s_val >= 65408;
            let cache_key = ("Ljava/lang/Short;", s_val as u64);
            if cacheable {
                if let Some(&cached) = ctx.vm.heap.valueof_cache.get(&cache_key) {
                    return Some(ctx.ok_val(cached as u64));
                }
            }
            let mut fields = HashMap::new();
            fields.insert("value".to_string(), s_val);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Short;".to_string(),
                fields,
            });
            if cacheable {
                ctx.vm.heap.valueof_cache.insert(cache_key, id);
            }
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Short", "shortValue") => {
            let this_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let val = fields.get("value").copied().unwrap_or(0);
                return Some(ctx.ok_val((val as i16 as u16) as u64));
            }
            Some(ctx.ok_val(0))
        }
        ("java/lang/Short", "parseShort") => {
            let (s, radix) = match parse_int_input(ctx) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            match i16::from_str_radix(&s, radix) {
                Ok(val) => Some(ctx.ok_val((val as u16) as u64)),
                Err(_) => Some(Err(number_format_error(&s))),
            }
        }
        ("java/lang/Short", "reverseBytes") => {
            let val = ctx.arg(0) as u16;
            Some(ctx.ok_val(val.swap_bytes() as u64))
        }
        ("java/lang/Short", "toString") => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let val = fields.get("value").copied().unwrap_or(0) as u16 as i16;
                    return Some(ctx.ok_string(&val.to_string()));
                }
                return Some(ctx.ok_string("0"));
            }
            let val = ctx.arg_i32(0) as i16;
            Some(ctx.ok_string(&val.to_string()))
        }

        ("java/lang/Character", "charCount") => {
            let cp = ctx.arg(0);
            Some(ctx.ok_val(if cp >= 0x10000 { 2 } else { 1 }))
        }
        ("java/lang/Character", "isDigit") => {
            let cp = ctx.arg(0);
            let b = if cp <= 127 {
                (cp as u8).is_ascii_digit()
            } else {
                char::from_u32(cp).map_or(false, |c| c.is_numeric())
            };
            Some(ctx.ok_bool(b))
        }
        ("java/lang/Character", "isLetter") => {
            let cp = ctx.arg(0);
            let b = char::from_u32(cp).map_or(false, |c| c.is_alphabetic());
            Some(ctx.ok_bool(b))
        }
        ("java/lang/Character", "isLetterOrDigit") => {
            let cp = ctx.arg(0);
            let b = char::from_u32(cp).map_or(false, |c| c.is_alphanumeric());
            Some(ctx.ok_bool(b))
        }
        ("java/lang/Character", "isWhitespace") => {
            let cp = ctx.arg(0);
            let b = char::from_u32(cp).map_or(false, |c| {
                c.is_whitespace() || (c >= '\u{001C}' && c <= '\u{001F}')
            });
            Some(ctx.ok_bool(b))
        }
        ("java/lang/Character", "toUpperCase") => {
            let cp = ctx.arg(0);
            let res = char::from_u32(cp)
                .and_then(|c| c.to_uppercase().next())
                .map(|c| c as u32)
                .unwrap_or(cp);
            Some(ctx.ok_val(res as u64))
        }
        ("java/lang/Character", "toLowerCase") => {
            let cp = ctx.arg(0);
            let res = char::from_u32(cp)
                .and_then(|c| c.to_lowercase().next())
                .map(|c| c as u32)
                .unwrap_or(cp);
            Some(ctx.ok_val(res as u64))
        }
        ("java/lang/Character", "isUpperCase") => {
            let cp = ctx.arg(0);
            let b = char::from_u32(cp).map_or(false, |c| c.is_uppercase());
            Some(ctx.ok_bool(b))
        }
        ("java/lang/Character", "isLowerCase") => {
            let cp = ctx.arg(0);
            let b = char::from_u32(cp).map_or(false, |c| c.is_lowercase());
            Some(ctx.ok_bool(b))
        }
        ("java/lang/Character", "digit") => {
            let cp = ctx.arg(0);
            let radix = ctx.arg(1);
            let res = if (2..=36).contains(&radix) {
                char::from_u32(cp)
                    .and_then(|c| c.to_digit(radix))
                    .map(|d| d as i32)
                    .unwrap_or(-1)
            } else {
                -1
            };
            Some(ctx.ok_val(res as u32 as u64))
        }
        ("java/lang/Character", "valueOf") => {
            let val = ctx.arg(0);
            let cache_key = ("Ljava/lang/Character;", val as u64);
            if val <= 127 {
                if let Some(&cached) = ctx.vm.heap.valueof_cache.get(&cache_key) {
                    return Some(ctx.ok_val(cached as u64));
                }
            }
            let mut fields = HashMap::new();
            fields.insert("value".to_string(), val);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Character;".to_string(),
                fields,
            });
            if val <= 127 {
                ctx.vm.heap.valueof_cache.insert(cache_key, id);
            }
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Character", "charValue") => {
            let this_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let val = fields.get("value").copied().unwrap_or(0);
                return Some(ctx.ok_val((val as u16) as u64));
            }
            Some(ctx.ok_val(0))
        }
        ("java/lang/Character", "toString") => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let cp = fields.get("value").copied().unwrap_or(0);
                    let s = char::from_u32(cp).map(|c| c.to_string()).unwrap_or_default();
                    return Some(ctx.ok_string(&s));
                }
                return Some(ctx.ok_string(""));
            }
            let cp = ctx.arg(0);
            let s = char::from_u32(cp).map(|c| c.to_string()).unwrap_or_default();
            Some(ctx.ok_string(&s))
        }
        ("java/lang/Boolean", "toString") => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let val = fields.get("value").copied().unwrap_or(0);
                    return Some(ctx.ok_string(if val != 0 { "true" } else { "false" }));
                }
                return Some(ctx.ok_string("false"));
            }
            Some(ctx.ok_string(if ctx.arg(0) != 0 { "true" } else { "false" }))
        }
        _ => None,
    }
}
