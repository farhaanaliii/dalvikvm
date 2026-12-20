use crate::native::call::NativeCall;
use crate::vm::{DalvikObject, InstanceFields, Vm};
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

fn parse_hex_float(s: &str) -> Option<f64> {
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => (-1.0, r),
        None => (1.0, s.strip_prefix('+').unwrap_or(s)),
    };

    let rest = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X"))?;
    let (mantissa_text, exp_text) = rest.split_once(['p', 'P'])?;
    let exp: i32 = exp_text.parse().ok()?;
    let (int_part, frac_part) = match mantissa_text.split_once('.') {
        Some((a, b)) => (a, b),
        None => (mantissa_text, ""),
    };

    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    if !int_part.chars().all(|c| c.is_ascii_hexdigit()) || !frac_part.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut mantissa: f64 = 0.0;

    for c in int_part.chars() {
        mantissa = mantissa * 16.0 + c.to_digit(16)? as f64;
    }

    let mut frac: f64 = 0.0;

    for c in frac_part.chars().rev() {
        frac = (frac + c.to_digit(16)? as f64) / 16.0;
    }

    mantissa += frac;
    Some(sign * mantissa * 2f64.powi(exp))
}

fn parse_java_double(s: &str) -> Option<f64> {
    let t = java_float_text(s);
    let unsigned = t.strip_prefix(['-', '+']).unwrap_or(t);
    if unsigned.starts_with("0x") || unsigned.starts_with("0X") {
        return parse_hex_float(t);
    }
    if unsigned == "Infinity" || unsigned == "NaN" {
        return t.parse::<f64>().ok();
    }
    if unsigned.eq_ignore_ascii_case("inf") || unsigned.eq_ignore_ascii_case("infinity") || unsigned.eq_ignore_ascii_case("nan") {
        return None;
    }

    t.parse::<f64>().ok()
}

fn parse_java_float(s: &str) -> Option<f32> {
    let t = java_float_text(s);
    let unsigned = t.strip_prefix(['-', '+']).unwrap_or(t);
    if unsigned.starts_with("0x") || unsigned.starts_with("0X") {
        return parse_hex_float(t).map(|v| v as f32);
    }
    if unsigned == "Infinity" || unsigned == "NaN" {
        return t.parse::<f32>().ok();
    }
    if unsigned.eq_ignore_ascii_case("inf") || unsigned.eq_ignore_ascii_case("infinity") || unsigned.eq_ignore_ascii_case("nan") {
        return None;
    }

    t.parse::<f32>().ok()
}

fn char_numeric_value(cp: u32) -> i32 {
    let Some(c) = char::from_u32(cp) else {
        return -1;
    };
    if c.is_ascii_digit() {
        return (cp - '0' as u32) as i32;
    }
    if c.is_ascii_lowercase() {
        return (cp - 'a' as u32 + 10) as i32;
    }
    if c.is_ascii_uppercase() {
        return (cp - 'A' as u32 + 10) as i32;
    }

    match cp {
        0x00BD | 0x00BC | 0x00BE | 0x2153 | 0x2154 | 0x2155 | 0x2156 | 0x2157 | 0x2158 | 0x2159 | 0x215A | 0x215B | 0x215C | 0x215D | 0x215E => -2,
        0x00B2 => 2,
        0x00B3 => 3,
        0x00B9 => 1,
        0x2070 => 0,
        0x2080..=0x2089 => (cp - 0x2080) as i32,
        0xFF10..=0xFF19 => (cp - 0xFF10) as i32,
        0x2160..=0x216B => (cp - 0x2160 + 1) as i32,
        0x2170..=0x217B => (cp - 0x2170 + 1) as i32,
        _ => -1,
    }
}

fn char_type(cp: u32) -> i32 {
    if (0xD800..0xE000).contains(&cp) {
        return 19;
    }
    let Some(c) = char::from_u32(cp) else {
        return 0;
    };
    if cp < 0x20 || (0x7F..0xA0).contains(&cp) {
        return 15;
    }

    match cp {
        0x20 | 0xA0 | 0x1680 | 0x202F | 0x205F | 0x3000 => return 12,
        0x2028 => return 13,
        0x2029 => return 14,
        0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0xFEFF => return 16,
        0x24 | 0xA2..=0xA5 | 0x20AC => return 26,
        _ => {}
    }

    if (0x2000..=0x200A).contains(&cp) {
        return 12;
    }
    if c.is_lowercase() {
        return 2;
    }
    if c.is_uppercase() {
        return 1;
    }
    if c.is_alphabetic() {
        return 5;
    }
    if c.is_ascii_digit() {
        return 9;
    }
    if matches!(cp, 0x00B2 | 0x00B3 | 0x00B9 | 0x00BC | 0x00BD | 0x00BE) {
        return 11;
    }
    if c.is_numeric() {
        return 9;
    }

    match c {
        '(' | '[' | '{' => 21,
        ')' | ']' | '}' => 22,
        '-' | '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}' => 20,
        '_' => 23,
        '+' | '<' | '=' | '>' | '|' | '~' => 25,
        '^' | '`' => 27,
        _ if c.is_ascii_punctuation() => 24,
        _ => 0,
    }
}

fn double_to_hex_string(v: f64) -> String {
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity".to_string() } else { "-Infinity".to_string() };
    }
    let bits = v.to_bits();
    let sign = if bits >> 63 == 1 { "-" } else { "" };
    let exp = ((bits >> 52) & 0x7ff) as i64;
    let mant = bits & 0x000F_FFFF_FFFF_FFFF;

    if exp == 0 && mant == 0 {
        return format!("{}0x0.0p0", sign);
    }
    let hex = format!("{:013x}", mant);
    let trimmed = hex.trim_end_matches('0');
    let frac = if trimmed.is_empty() { "0" } else { trimmed };

    if exp == 0 {
        return format!("{}0x0.{}p-1022", sign, frac);
    }

    format!("{}0x1.{}p{}", sign, frac, exp - 1023)
}

fn float_to_hex_string(v: f32) -> String {
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity".to_string() } else { "-Infinity".to_string() };
    }
    let bits = v.to_bits();
    let sign = if bits >> 31 == 1 { "-" } else { "" };
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = (bits & 0x7F_FFFF) << 1;

    if exp == 0 && mant == 0 {
        return format!("{}0x0.0p0", sign);
    }
    let hex = format!("{:06x}", mant);
    let trimmed = hex.trim_end_matches('0');
    let frac = if trimmed.is_empty() { "0" } else { trimmed };

    if exp == 0 {
        return format!("{}0x0.{}p-126", sign, frac);
    }

    format!("{}0x1.{}p{}", sign, frac, exp - 127)
}

fn parse_int_input(ctx: &NativeCall) -> Result<(String, u32), String> {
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

pub fn invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let clean = clean_class_name(ctx.class);
    match (clean, ctx.method) {
        ("java/lang/Boolean", crate::vm::METHOD_EQUALS) | ("java/lang/Byte", crate::vm::METHOD_EQUALS) | ("java/lang/Character", crate::vm::METHOD_EQUALS) | ("java/lang/Short", crate::vm::METHOD_EQUALS) | ("java/lang/Integer", crate::vm::METHOD_EQUALS) | ("java/lang/Long", crate::vm::METHOD_EQUALS) | ("java/lang/Float", crate::vm::METHOD_EQUALS) | ("java/lang/Double", crate::vm::METHOD_EQUALS) => {
            Some(wrapper_equals(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state))
        }

        ("java/lang/Double", "isNaN") => Some(double_is_nan(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Double", "isInfinite") => Some(double_is_infinite(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Double", "doubleToRawLongBits") | ("java/lang/Double", "doubleToLongBits") | ("java/lang/Double", "longBitsToDouble") => {
            Some(ctx.ok_val(ctx.arg_u64(0)))
        }

        ("java/lang/Double", crate::vm::METHOD_VALUE_OF) => {
            let (low, high) = if ctx.sig.map_or(false, |s| s.starts_with("(Ljava/lang/String;")) {
                let s = ctx.vm.heap.get_string(ctx.arg(0)).unwrap_or("");
                match parse_java_double(s) {
                    Some(v) => (v.to_bits() as u32, (v.to_bits() >> 32) as u32),
                    None => return Some(Err(format!("java.lang.NumberFormatException: For input string: \"{}\"", s))),
                }
            } else {
                (ctx.arg(0), ctx.arg(1))
            };

            let fields = InstanceFields::wrapper(low, Some(high));
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/Double;"),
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

        ("java/lang/Double", crate::vm::METHOD_TO_STRING) => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let low = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0) as u64;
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

        ("java/lang/Double", "doubleValue") => Some(long_long_value(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Float", "isNaN") => Some(float_is_nan(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Float", "isInfinite") => Some(float_is_infinite(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Float", "floatToRawIntBits") | ("java/lang/Float", "floatToIntBits") | ("java/lang/Float", "intBitsToFloat") => {
            let bits = ctx.arg(0);
            Some(ctx.ok_val(bits as u64))
        }

        ("java/lang/Float", crate::vm::METHOD_VALUE_OF) => {
            let bits = if ctx.sig.map_or(false, |s| s.starts_with("(Ljava/lang/String;")) {
                let s = ctx.vm.heap.get_string(ctx.arg(0)).unwrap_or("");
                match parse_java_float(s) {
                    Some(v) => v.to_bits(),
                    None => return Some(Err(format!("java.lang.NumberFormatException: For input string: \"{}\"", s))),
                }
            } else {
                ctx.arg(0)
            };

            let fields = InstanceFields::wrapper(bits, None);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/Float;"),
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

        ("java/lang/Float", crate::vm::METHOD_TO_STRING) => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let bits = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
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

        ("java/lang/Float", "floatValue") => Some(wrapper_value(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Integer", crate::vm::METHOD_VALUE_OF) => {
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

            let id = ctx.vm.heap.integer_value_of(val);
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Integer", "intValue") => Some(integer_int_value(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Integer", "parseInt") => Some(integer_parse_int(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Integer", "min") => {
            Some(ctx.ok_val(ctx.arg_i32(0).min(ctx.arg_i32(1)) as u32 as u64))
        }

        ("java/lang/Integer", "max") => {
            Some(ctx.ok_val(ctx.arg_i32(0).max(ctx.arg_i32(1)) as u32 as u64))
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

        ("java/lang/Integer", "numberOfLeadingZeros") => Some(integer_number_of_leading_zeros(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Integer", "numberOfTrailingZeros") => Some(integer_number_of_trailing_zeros(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Integer", "bitCount") => Some(integer_bit_count(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Integer", "highestOneBit") => Some(integer_highest_one_bit(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Integer", "lowestOneBit") => {
            let val = ctx.arg_i32(0);
            let res = (val & -val) as u32;

            Some(ctx.ok_val(res as u64))
        }

        ("java/lang/Integer", "rotateLeft") => Some(integer_rotate_left(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Integer", "rotateRight") => Some(integer_rotate_right(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Integer", "reverse") => {
            let val = ctx.arg(0);
            Some(ctx.ok_val(val.reverse_bits() as u64))
        }

        ("java/lang/Integer", "reverseBytes") => {
            let val = ctx.arg(0);
            Some(ctx.ok_val(val.swap_bytes() as u64))
        }

        ("java/lang/Integer", crate::vm::METHOD_TO_STRING) => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let val = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as i32;
                    return Some(ctx.ok_string(&val.to_string()));
                }

                return Some(ctx.ok_string("0"));
            }

            let val = ctx.arg_i32(0);
            if ctx.args.len() > 1 {
                let radix = ctx.arg_i32(1);
                if !(2..=36).contains(&radix) {
                    return Some(ctx.ok_string(&val.to_string()));
                }

                let mut magnitude = (val as i64).unsigned_abs();
                let mut digits = Vec::new();
                if magnitude == 0 {
                    digits.push(b'0');
                }

                while magnitude > 0 {
                    let digit = (magnitude % radix as u64) as u8;
                    digits.push(if digit < 10 { b'0' + digit } else { b'a' + digit - 10 });
                    magnitude /= radix as u64;
                }

                if val < 0 {
                    digits.push(b'-');
                }

                digits.reverse();
                return Some(ctx.ok_string(std::str::from_utf8(&digits).unwrap_or("0")));
            }

            Some(ctx.ok_string(&val.to_string()))
        }

        ("java/lang/Integer", crate::vm::METHOD_COMPARE_TO) => Some(integer_compare_to(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Integer", "compare") | ("java/lang/Byte", "compare") | ("java/lang/Short", "compare") => Some(integer_compare(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Long", crate::vm::METHOD_COMPARE_TO) => {
            let read = |vm: &crate::vm::Vm, id: u32| -> i64 {
                match vm.heap.get(id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        let low = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
                        let high = fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0) as u64;

                        (low | (high << 32)) as i64
                    }

                    _ => 0,
                }
            };

            let a = read(ctx.vm, ctx.arg(0));
            let b = read(ctx.vm, ctx.arg(1));

            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }

        ("java/lang/Long", "compare") => Some(long_compare(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Byte", crate::vm::METHOD_COMPARE_TO) => {
            let this_id = ctx.arg(0);
            let other_id = ctx.arg(1);
            let a = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u8 as i8 as i32,
                _ => 0,
            };

            let b = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u8 as i8 as i32,
                _ => 0,
            };

            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }

        ("java/lang/Short", crate::vm::METHOD_COMPARE_TO) => {
            let this_id = ctx.arg(0);
            let other_id = ctx.arg(1);
            let a = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u16 as i16 as i32,
                _ => 0,
            };

            let b = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u16 as i16 as i32,
                _ => 0,
            };

            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }

        ("java/lang/Character", crate::vm::METHOD_COMPARE_TO) => {
            let this_id = ctx.arg(0);
            let other_id = ctx.arg(1);
            let a = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u16,
                _ => 0,
            };

            let b = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u16,
                _ => 0,
            };

            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }

        ("java/lang/Character", "compare") => Some(character_compare(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Boolean", crate::vm::METHOD_COMPARE_TO) => {
            let this_id = ctx.arg(0);
            let other_id = ctx.arg(1);
            let a = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) != 0,
                _ => false,
            };

            let b = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) != 0,
                _ => false,
            };

            Some(ctx.ok_val((a.cmp(&b) as i32) as u32 as u64))
        }

        ("java/lang/Boolean", "compare") => Some(boolean_compare(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Float", crate::vm::METHOD_COMPARE_TO) => {
            let read = |vm: &crate::vm::Vm, id: u32| -> f32 {
                match vm.heap.get(id) {
                    Some(DalvikObject::Instance { fields, .. }) => f32::from_bits(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0)),
                    _ => 0.0,
                }
            };

            let a = read(ctx.vm, ctx.arg(0));
            let b = read(ctx.vm, ctx.arg(1));

            Some(ctx.ok_val((float_compare(a, b)) as u32 as u64))
        }

        ("java/lang/Float", "compare") => Some(float_compare_static(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Double", crate::vm::METHOD_COMPARE_TO) => {
            let read = |vm: &crate::vm::Vm, id: u32| -> f64 {
                match vm.heap.get(id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        let low = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
                        let high = fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0) as u64;

                        f64::from_bits(low | (high << 32))
                    }

                    _ => 0.0,
                }
            };

            let a = read(ctx.vm, ctx.arg(0));
            let b = read(ctx.vm, ctx.arg(1));

            Some(ctx.ok_val((double_compare(a, b)) as u32 as u64))
        }

        ("java/lang/Double", "compare") => Some(double_compare_static(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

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

        ("java/lang/Long", "rotateLeft") => Some(long_rotate_left(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Long", "rotateRight") => Some(long_rotate_right(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Long", "reverse") => {
            let val = ctx.arg_u64(0);
            Some(ctx.ok_val(val.reverse_bits()))
        }

        ("java/lang/Long", "reverseBytes") => {
            let val = ctx.arg_u64(0);
            Some(ctx.ok_val(val.swap_bytes()))
        }

        ("java/lang/Long", crate::vm::METHOD_TO_STRING) => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let low = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0) as u64;

                    return Some(ctx.ok_string(&((low | (high << 32)) as i64).to_string()));
                }

                return Some(ctx.ok_string("0"));
            }

            let val = ctx.arg_u64(0) as i64;
            if ctx.args.len() > 2 {
                let radix = ctx.arg_i32(2);
                if !(2..=36).contains(&radix) {
                    return Some(ctx.ok_string(&val.to_string()));
                }

                let mut magnitude = val.unsigned_abs();
                let mut digits = Vec::new();
                if magnitude == 0 {
                    digits.push(b'0');
                }

                while magnitude > 0 {
                    let digit = (magnitude % radix as u64) as u8;
                    digits.push(if digit < 10 { b'0' + digit } else { b'a' + digit - 10 });
                    magnitude /= radix as u64;
                }

                if val < 0 {
                    digits.push(b'-');
                }

                digits.reverse();
                return Some(ctx.ok_string(std::str::from_utf8(&digits).unwrap_or("0")));
            }

            Some(ctx.ok_string(&val.to_string()))
        }

        ("java/lang/Long", crate::vm::METHOD_VALUE_OF) => {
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

            let fields = InstanceFields::wrapper(low, Some(high));
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/Long;"),
                fields,
            });

            if (-128..=127).contains(&(bits as i64)) {
                ctx.vm.heap.valueof_cache.insert(cache_key, id);
            }

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Long", "longValue") => Some(long_long_value(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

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

        ("java/lang/Boolean", crate::vm::METHOD_VALUE_OF) => {
            let val = if ctx.sig.map_or(false, |s| s.starts_with("(Ljava/lang/String;")) {
                let s = ctx.vm.heap.get_string(ctx.arg(0)).unwrap_or("");
                if s.eq_ignore_ascii_case("true") { 1 } else { 0 }
            } else if ctx.arg(0) != 0 { 1 } else { 0 };

            let cache_key = ("Ljava/lang/Boolean;", val as u64);
            if let Some(&cached) = ctx.vm.heap.valueof_cache.get(&cache_key) {
                return Some(ctx.ok_val(cached as u64));
            }
            let fields = InstanceFields::wrapper(val, None);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/Boolean;"),
                fields,
            });

            ctx.vm.heap.valueof_cache.insert(cache_key, id);
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Boolean", "booleanValue") => Some(wrapper_value(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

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

        ("java/lang/Byte", crate::vm::METHOD_VALUE_OF) => {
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
            let fields = InstanceFields::wrapper(b, None);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/Byte;"),
                fields,
            });

            ctx.vm.heap.valueof_cache.insert(cache_key, id);
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Byte", "byteValue") => Some(byte_byte_value(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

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

        ("java/lang/Byte", crate::vm::METHOD_TO_STRING) => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let val = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u8 as i8;
                    return Some(ctx.ok_string(&val.to_string()));
                }

                return Some(ctx.ok_string("0"));
            }

            let val = ctx.arg_i32(0) as i8;
            Some(ctx.ok_string(&val.to_string()))
        }

        ("java/lang/Short", crate::vm::METHOD_VALUE_OF) => {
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

            let fields = InstanceFields::wrapper(s_val, None);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/Short;"),
                fields,
            });

            if cacheable {
                ctx.vm.heap.valueof_cache.insert(cache_key, id);
            }

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Short", "shortValue") => Some(short_short_value(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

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

        ("java/lang/Short", crate::vm::METHOD_TO_STRING) => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let val = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u16 as i16;
                    return Some(ctx.ok_string(&val.to_string()));
                }

                return Some(ctx.ok_string("0"));
            }

            let val = ctx.arg_i32(0) as i16;
            Some(ctx.ok_string(&val.to_string()))
        }

        ("java/lang/Character", "charCount") => Some(character_char_count(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Character", "isDigit") => Some(character_is_digit(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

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

        ("java/lang/Character", "forDigit") => {
            let digit = ctx.arg(0) as i32;
            let radix = ctx.arg(1) as i32;
            let res: u32 = if (2..=36).contains(&radix) && digit >= 0 && digit < radix {
                if digit < 10 {
                    ('0' as u32) + digit as u32
                } else {
                    ('a' as u32) + (digit as u32 - 10)
                }
            } else {
                0
            };

            Some(ctx.ok_val(res as u64))
        }

        ("java/lang/Character", "getNumericValue") => {
            let cp = ctx.arg(0);
            let res = char_numeric_value(cp);

            Some(ctx.ok_val(res as u32 as u64))
        }

        ("java/lang/Character", "getType") => {
            let cp = ctx.arg(0);
            let res = char_type(cp);

            Some(ctx.ok_val(res as u32 as u64))
        }

        ("java/lang/Character", "toCodePoint") => {
            let high = ctx.arg(0);
            let low = ctx.arg(1);
            let res = ((high.wrapping_sub(0xD800)) << 10) + low.wrapping_sub(0xDC00) + 0x10000;

            Some(ctx.ok_val(res as u64))
        }

        ("java/lang/Character", "reverseBytes") => {
            let c = ctx.arg(0);
            let res = ((c & 0xFF) << 8) | ((c >> 8) & 0xFF);

            Some(ctx.ok_val(res as u64))
        }

        ("java/lang/Character", "isSpaceChar") => {
            let cp = ctx.arg(0);
            let res = matches!(cp, 0x20 | 0xA0 | 0x1680 | 0x202F | 0x205F | 0x3000) || (0x2000..=0x200A).contains(&cp);

            Some(ctx.ok_bool(res))
        }

        ("java/lang/Double", "toHexString") => {
            let v = f64::from_bits(ctx.arg_u64(0));
            let id = ctx.vm.heap.alloc_string(&double_to_hex_string(v));

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Float", "toHexString") => {
            let v = f32::from_bits(ctx.arg(0));
            let id = ctx.vm.heap.alloc_string(&float_to_hex_string(v));

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Character", "codePointAt")
        | ("java/lang/Character", "codePointBefore")
        | ("java/lang/Character", "codePointCount")
        | ("java/lang/Character", "offsetByCodePoints") => {
            let units: Vec<u16> = if ctx.sig.map_or(false, |sig| sig.contains("[C")) {
                match ctx.vm.heap.get(ctx.arg(0)) {
                    Some(DalvikObject::Array { data: crate::vm::ArrayData::Char(chars), .. }) => chars.clone(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                }
            } else {
                match ctx.vm.heap.get_string(ctx.arg(0)) {
                    Some(text) => text.encode_utf16().collect(),
                    None => {
                        if ctx.arg(0) == 0 {
                            return Some(Err("java.lang.NullPointerException".to_string()));
                        }

                        match crate::interp::invoke_instance_method(ctx.vm, ctx.arg(0), crate::vm::METHOD_TO_STRING, &[]) {
                            Ok(text_id) => ctx.vm.heap.get_string(text_id as u32).map(|text| text.encode_utf16().collect()).unwrap_or_default(),
                            Err(e) => return Some(Err(e)),
                        }
                    }
                }
            };

            let code_point_at = |index: usize| -> u32 {
                let high = units[index] as u32;
                if (0xD800..0xDC00).contains(&high) && index + 1 < units.len() {
                    let low = units[index + 1] as u32;
                    if (0xDC00..0xE000).contains(&low) {
                        return ((high - 0xD800) << 10) + (low - 0xDC00) + 0x10000;
                    }
                }

                high
            };

            let result = match ctx.method {
                "codePointAt" => {
                    let index = ctx.arg_i32(1);
                    if index < 0 || index as usize >= units.len() {
                        return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                    }

                    code_point_at(index as usize) as i32
                }
                "codePointBefore" => {
                    let index = ctx.arg_i32(1);
                    if index <= 0 || index as usize > units.len() {
                        return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                    }

                    let mut start = index as usize - 1;
                    if start > 0 {
                        let low = units[start] as u32;
                        let high = units[start - 1] as u32;
                        if (0xDC00..0xE000).contains(&low) && (0xD800..0xDC00).contains(&high) {
                            start -= 1;
                        }
                    }

                    code_point_at(start) as i32
                }
                "codePointCount" => {
                    let begin = ctx.arg_i32(1);
                    let end = ctx.arg_i32(2);
                    if begin < 0 || end > units.len() as i32 || begin > end {
                        return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                    }

                    let mut count = 0i32;
                    let mut index = begin as usize;
                    while index < end as usize {
                        let high = units[index] as u32;
                        index += if (0xD800..0xDC00).contains(&high)
                            && index + 1 < end as usize
                            && (0xDC00..0xE000).contains(&(units[index + 1] as u32))
                        {
                            2
                        } else {
                            1
                        };
                        count += 1;
                    }

                    count
                }
                _ => {
                    let index = ctx.arg_i32(1);
                    let offset = ctx.arg_i32(2);
                    if index < 0 || index as usize > units.len() {
                        return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                    }

                    let mut position = index as usize;
                    let mut remaining = offset;
                    while remaining > 0 {
                        if position >= units.len() {
                            return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                        }

                        let high = units[position] as u32;
                        position += if (0xD800..0xDC00).contains(&high)
                            && position + 1 < units.len()
                            && (0xDC00..0xE000).contains(&(units[position + 1] as u32))
                        {
                            2
                        } else {
                            1
                        };
                        remaining -= 1;
                    }

                    while remaining < 0 {
                        if position == 0 {
                            return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                        }

                        position -= 1;
                        if position > 0 {
                            let low = units[position] as u32;
                            let high = units[position - 1] as u32;
                            if (0xDC00..0xE000).contains(&low) && (0xD800..0xDC00).contains(&high) {
                                position -= 1;
                            }
                        }

                        remaining += 1;
                    }

                    position as i32
                }
            };

            Some(ctx.ok_val(result as u32 as u64))
        }

        ("java/lang/Character", "toChars") => {
            let code_point = ctx.arg(0);
            let chars: Vec<u16> = match char::from_u32(code_point) {
                Some(c) => {
                    let mut buffer = [0u16; 2];
                    c.encode_utf16(&mut buffer).to_vec()
                }
                None => return Some(Err("java.lang.IllegalArgumentException".to_string())),
            };

            if ctx.args.len() > 1 {
                let array_id = ctx.arg(1);
                let offset = ctx.arg_i32(2);
                if offset < 0 {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }

                match ctx.vm.heap.get_mut(array_id) {
                    Some(DalvikObject::Array { data: crate::vm::ArrayData::Char(target), .. }) => {
                        if offset as usize + chars.len() > target.len() {
                            return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                        }

                        target[offset as usize..offset as usize + chars.len()].copy_from_slice(&chars);
                    }
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                }

                return Some(ctx.ok_val(chars.len() as u64));
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("[C"),
                data: crate::vm::ArrayData::Char(chars),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/lang/Character", "isHighSurrogate")
        | ("java/lang/Character", "isLowSurrogate")
        | ("java/lang/Character", "isSurrogate")
        | ("java/lang/Character", "isSupplementaryCodePoint")
        | ("java/lang/Character", "isValidCodePoint") => {
            let value = ctx.arg(0);
            let result = match ctx.method {
                "isHighSurrogate" => (0xD800..0xDC00).contains(&value),
                "isLowSurrogate" => (0xDC00..0xE000).contains(&value),
                "isSurrogate" => (0xD800..0xE000).contains(&value),
                "isSupplementaryCodePoint" => (0x10000..=0x10FFFF).contains(&value),
                _ => value <= 0x10FFFF,
            };

            Some(ctx.ok_bool(result))
        }

        ("java/lang/Character", crate::vm::METHOD_VALUE_OF) => Some(character_value_of(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Character", "charValue") => Some(character_char_value(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Character", crate::vm::METHOD_TO_STRING) => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let cp = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
                    let s = char::from_u32(cp).map(|c| c.to_string()).unwrap_or_default();

                    return Some(ctx.ok_string(&s));
                }

                return Some(ctx.ok_string(""));
            }

            let cp = ctx.arg(0);
            let s = char::from_u32(cp).map(|c| c.to_string()).unwrap_or_default();

            Some(ctx.ok_string(&s))
        }

        ("java/lang/Boolean", crate::vm::METHOD_TO_STRING) => {
            if ctx.shorty == "L" || ctx.shorty.is_empty() {
                let this_id = ctx.arg(0);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let val = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
                    return Some(ctx.ok_string(if val != 0 { "true" } else { "false" }));
                }

                return Some(ctx.ok_string("false"));
            }

            Some(ctx.ok_string(if ctx.arg(0) != 0 { "true" } else { "false" }))
        }

        _ => None,
    }
}

// Direct-dispatch bodies: the generic arm and the direct table
// both call these, so there is one implementation per method.

pub(crate) fn double_is_nan<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let bits = (args.first().copied().unwrap_or(0) as u64) | ((args.get(1).copied().unwrap_or(0) as u64) << 32);
    Ok(Some(if f64::from_bits(bits).is_nan() { 1 } else { 0 }))

}

pub(crate) fn double_is_infinite<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let bits = (args.first().copied().unwrap_or(0) as u64) | ((args.get(1).copied().unwrap_or(0) as u64) << 32);
    Ok(Some(if f64::from_bits(bits).is_infinite() { 1 } else { 0 }))

}

pub(crate) fn float_is_nan<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    Ok(Some(if f32::from_bits(args.first().copied().unwrap_or(0)).is_nan() { 1 } else { 0 }))

}

pub(crate) fn float_is_infinite<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    Ok(Some(if f32::from_bits(args.first().copied().unwrap_or(0)).is_infinite() { 1 } else { 0 }))

}

pub(crate) fn integer_rotate_left<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    Ok(Some(args.first().copied().unwrap_or(0).rotate_left(args.get(1).copied().unwrap_or(0)) as u64))

}

pub(crate) fn integer_rotate_right<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    Ok(Some(args.first().copied().unwrap_or(0).rotate_right(args.get(1).copied().unwrap_or(0)) as u64))

}

pub(crate) fn long_rotate_left<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let bits = (args.first().copied().unwrap_or(0) as u64) | ((args.get(1).copied().unwrap_or(0) as u64) << 32);
    Ok(Some(bits.rotate_left(args.get(2).copied().unwrap_or(0))))

}

pub(crate) fn long_rotate_right<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let bits = (args.first().copied().unwrap_or(0) as u64) | ((args.get(1).copied().unwrap_or(0) as u64) << 32);
    Ok(Some(bits.rotate_right(args.get(2).copied().unwrap_or(0))))

}

pub(crate) fn integer_compare<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let a = args.first().copied().unwrap_or(0) as i32;
    let b = args.get(1).copied().unwrap_or(0) as i32;
    Ok(Some((a.cmp(&b) as i32) as u32 as u64))

}

pub(crate) fn long_compare<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let a = ((args.first().copied().unwrap_or(0) as u64) | ((args.get(1).copied().unwrap_or(0) as u64) << 32)) as i64;
    let b = ((args.get(2).copied().unwrap_or(0) as u64) | ((args.get(3).copied().unwrap_or(0) as u64) << 32)) as i64;
    Ok(Some((a.cmp(&b) as i32) as u32 as u64))

}

pub(crate) fn boolean_compare<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let a = args.first().copied().unwrap_or(0) != 0;
    let b = args.get(1).copied().unwrap_or(0) != 0;
    Ok(Some((a.cmp(&b) as i32) as u32 as u64))

}

pub(crate) fn character_compare<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let a = args.first().copied().unwrap_or(0) as u16;
    let b = args.get(1).copied().unwrap_or(0) as u16;
    Ok(Some((a.cmp(&b) as i32) as u32 as u64))

}

pub(crate) fn float_compare_static<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let a = f32::from_bits(args.first().copied().unwrap_or(0));
    let b = f32::from_bits(args.get(1).copied().unwrap_or(0));
    Ok(Some(float_compare(a, b) as u32 as u64))

}

pub(crate) fn double_compare_static<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let a = f64::from_bits((args.first().copied().unwrap_or(0) as u64) | ((args.get(1).copied().unwrap_or(0) as u64) << 32));
    let b = f64::from_bits((args.get(2).copied().unwrap_or(0) as u64) | ((args.get(3).copied().unwrap_or(0) as u64) << 32));
    Ok(Some(double_compare(a, b) as u32 as u64))

}

pub(crate) fn integer_number_of_leading_zeros<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    Ok(Some(args.first().copied().unwrap_or(0).leading_zeros() as u64))

}

pub(crate) fn integer_number_of_trailing_zeros<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    Ok(Some(args.first().copied().unwrap_or(0).trailing_zeros() as u64))

}

pub(crate) fn integer_bit_count<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    Ok(Some(args.first().copied().unwrap_or(0).count_ones() as u64))

}

pub(crate) fn integer_highest_one_bit<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let val = args.first().copied().unwrap_or(0);
    Ok(Some(if val == 0 { 0 } else { 1u32 << (31 - val.leading_zeros()) } as u64))

}

pub(crate) fn integer_parse_int<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let s_id = args.first().copied().unwrap_or(0);
    if s_id == 0 {
        return Err("java.lang.NumberFormatException: Cannot parse null string".to_string());
    }

    let radix = args.get(1).copied().unwrap_or(10);
    if !(2..=36).contains(&radix) {
        return Err("java.lang.NumberFormatException: radix out of range".to_string());
    }

    let s = vm.heap.get_string(s_id).unwrap_or("");
    match i32::from_str_radix(s, radix) {
        Ok(val) => Ok(Some(val as u32 as u64)),
        Err(_) => Err(number_format_error(s)),
    }

}

pub(crate) fn integer_value_of<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let val = args.first().copied().unwrap_or(0);
    Ok(Some(vm.heap.integer_value_of(val) as u64))

}

pub(crate) fn integer_compare_to<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let a = match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => fields.value_field() as i32,
        _ => 0,
    };

    let b = match vm.heap.get(args.get(1).copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => fields.value_field() as i32,
        _ => 0,
    };

    Ok(Some((a.cmp(&b) as i32) as u32 as u64))

}

pub(crate) fn integer_int_value<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.value_field() as u64)),
        _ => Ok(Some(0)),
    }

}

pub(crate) fn wrapper_value_of(vm: &mut Vm, class: &'static str, low: u32, high: Option<u32>, cacheable: bool) -> Result<Option<u64>, String> {
    let bits = (low as u64) | ((high.unwrap_or(0) as u64) << 32);
    let cache_key = (class, bits);
    if cacheable {
        if let Some(&cached) = vm.heap.valueof_cache.get(&cache_key) {
            return Ok(Some(cached as u64));
        }
    }

    let id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name(class),
        fields: InstanceFields::wrapper(low, high),
    });

    if cacheable {
        vm.heap.valueof_cache.insert(cache_key, id);
    }

    Ok(Some(id as u64))
}

pub(crate) fn long_value_of<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let low = args.first().copied().unwrap_or(0);
    let high = args.get(1).copied().unwrap_or(0);
    let bits = (low as u64) | ((high as u64) << 32);

    wrapper_value_of(vm, "Ljava/lang/Long;", low, Some(high), (-128..=127).contains(&(bits as i64)))

}

pub(crate) fn boolean_value_of<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let val = if args.first().copied().unwrap_or(0) != 0 { 1 } else { 0 };
    wrapper_value_of(vm, "Ljava/lang/Boolean;", val, None, true)

}

pub(crate) fn byte_value_of<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let val = (args.first().copied().unwrap_or(0) as i8 as u8) as u32;
    wrapper_value_of(vm, "Ljava/lang/Byte;", val, None, true)

}

pub(crate) fn short_value_of<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let val = (args.first().copied().unwrap_or(0) as i16 as u16) as u32;
    wrapper_value_of(vm, "Ljava/lang/Short;", val, None, val <= 127 || val >= 65408)

}

pub(crate) fn character_value_of<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let val = args.first().copied().unwrap_or(0);
    wrapper_value_of(vm, "Ljava/lang/Character;", val, None, val <= 127)

}

pub(crate) fn float_value_of<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    wrapper_value_of(vm, "Ljava/lang/Float;", args.first().copied().unwrap_or(0), None, false)

}

pub(crate) fn double_value_of<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let low = args.first().copied().unwrap_or(0);
    let high = args.get(1).copied().unwrap_or(0);

    wrapper_value_of(vm, "Ljava/lang/Double;", low, Some(high), false)

}

pub(crate) fn wrapper_value<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.value_field() as u64)),
        _ => Ok(Some(0)),
    }

}

pub(crate) fn wrapper_equals<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    if a_id == b_id {
        return Ok(Some(1));
    }

    let eq = match (vm.heap.get(a_id), vm.heap.get(b_id)) {
        (Some(DalvikObject::Instance { class_name: ca, fields: fa }), Some(DalvikObject::Instance { class_name: cb, fields: fb })) => {
            if ca != cb {
                false
            } else if &**ca == "Ljava/lang/Float;" {
                let a = f32::from_bits(fa.value_field());
                let b = f32::from_bits(fb.value_field());

                a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
            } else if &**ca == "Ljava/lang/Double;" {
                let a = f64::from_bits(fa.wrapper_wide());
                let b = f64::from_bits(fb.wrapper_wide());

                a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
            } else if &**ca == "Ljava/lang/Long;" {
                fa.wrapper_wide() == fb.wrapper_wide()
            } else {
                fa.value_field() == fb.value_field()
            }
        }
        _ => false,
    };

    Ok(Some(if eq { 1 } else { 0 }))

}

pub(crate) fn long_long_value<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.wrapper_wide())),
        _ => Ok(Some(0)),
    }

}

pub(crate) fn byte_byte_value<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some((fields.value_field() as u8) as u64)),
        _ => Ok(Some(0)),
    }

}

pub(crate) fn short_short_value<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some((fields.value_field() as i16 as u16) as u64)),
        _ => Ok(Some(0)),
    }

}

pub(crate) fn character_char_value<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some((fields.value_field() as u16) as u64)),
        _ => Ok(Some(0)),
    }

}

pub(crate) fn character_char_count<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let cp = args.first().copied().unwrap_or(0);
    Ok(Some(if cp >= 0x10000 { 2 } else { 1 }))

}

pub(crate) fn character_is_digit<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let cp = args.first().copied().unwrap_or(0);
    let b = if cp <= 127 {
        (cp as u8).is_ascii_digit()
    } else {
        char::from_u32(cp).map_or(false, |c| c.is_numeric())
    };

    Ok(Some(if b { 1 } else { 0 }))

}

pub(crate) fn character_is_whitespace<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let cp = args.first().copied().unwrap_or(0);
    let b = if cp <= 127 {
        (cp as u8).is_ascii_whitespace()
    } else {
        char::from_u32(cp).map_or(false, |c| c.is_whitespace())
    };

    Ok(Some(if b { 1 } else { 0 }))

}
