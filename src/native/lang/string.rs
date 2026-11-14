use crate::native::common::{clean_class_name, format_arg, to_i8_vec};
use crate::native::context::NativeContext;
use crate::vm::{ArrayData, DalvikObject};

fn java_format(fmt: &str, args: &[String]) -> String {
    let mut out = String::new();
    let mut chars = fmt.chars().peekable();
    let mut arg_idx = 0;
    while let Some(c) = chars.next() {
        if c == '%' {
            if chars.peek() == Some(&'%') {
                chars.next();
                out.push('%');
                continue;
            }
            if chars.peek() == Some(&'n') {
                chars.next();
                out.push('\n');
                continue;
            }
            let mut num_str = String::new();
            let mut is_pos = false;
            while let Some(&nc) = chars.peek() {
                if nc.is_ascii_digit() {
                    num_str.push(nc);
                    chars.next();
                } else if nc == '$' {
                    chars.next();
                    is_pos = true;
                    break;
                } else {
                    break;
                }
            }
            while let Some(&nc) = chars.peek() {
                if nc.is_ascii_digit() || nc == '-' || nc == '+' || nc == '0' || nc == ' ' || nc == '#' || nc == ',' || nc == '.' {
                    chars.next();
                } else {
                    break;
                }
            }
            let _conv = chars.next().unwrap_or('%');
            let target_idx = if is_pos {
                num_str.parse::<usize>().unwrap_or(1).saturating_sub(1)
            } else {
                let idx = arg_idx;
                arg_idx += 1;
                idx
            };
            if let Some(val) = args.get(target_idx) {
                out.push_str(val);
            } else {
                out.push_str("null");
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    let clean = clean_class_name(ctx.class);
    match (clean, ctx.method) {
        ("java/lang/StringBuilder", "<init>") | ("java/lang/StringBuffer", "<init>") => {
            let this_id = ctx.arg(0);
            let init_str = if ctx.sig == Some("(Ljava/lang/String;)V") || ctx.sig == Some("(Ljava/lang/CharSequence;)V") || (ctx.sig.is_none() && ctx.args.len() > 1 && ctx.vm.heap.get_string(ctx.args[1]).is_some()) {
                let str_id = ctx.args[1];
                ctx.vm.heap.get_string(str_id).unwrap_or("").to_string()
            } else {
                String::new()
            };
            let str_id = ctx.vm.heap.alloc_string(&init_str);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), str_id);
            }
            Some(ctx.ok_void())
        }
        ("java/lang/StringBuilder", "append") | ("java/lang/StringBuffer", "append") => {
            let this_id = ctx.arg(0);
            let rest_args = if ctx.args.len() > 1 { &ctx.args[1..] } else { &[] };
            let append_str = if ctx.sig == Some("([C)Ljava/lang/StringBuilder;") || ctx.sig == Some("([C)Ljava/lang/StringBuffer;") {
                let arr_id = rest_args.first().copied().unwrap_or(0);
                match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data, .. }) => match data {
                        ArrayData::Char(c) => c.iter().map(|&ch| char::from_u32(ch as u32).unwrap_or('\u{FFFD}')).collect(),
                        ArrayData::Short(s) => s.iter().map(|&ch| char::from_u32((ch as u16) as u32).unwrap_or('\u{FFFD}')).collect(),
                        _ => String::new(),
                    },
                    _ => "null".to_string(),
                }
            } else if ctx.sig == Some("([CII)Ljava/lang/StringBuilder;") || ctx.sig == Some("([CII)Ljava/lang/StringBuffer;") {
                let arr_id = rest_args.first().copied().unwrap_or(0);
                let offset = rest_args.get(1).copied().unwrap_or(0) as usize;
                let len = rest_args.get(2).copied().unwrap_or(0) as usize;
                match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data, .. }) => match data {
                        ArrayData::Char(c) => c.iter().skip(offset).take(len).map(|&ch| char::from_u32(ch as u32).unwrap_or('\u{FFFD}')).collect(),
                        ArrayData::Short(s) => s.iter().skip(offset).take(len).map(|&ch| char::from_u32((ch as u16) as u32).unwrap_or('\u{FFFD}')).collect(),
                        _ => String::new(),
                    },
                    _ => String::new(),
                }
            } else if ctx.shorty == "LL" || ctx.shorty.starts_with("LL") {
                let obj_id = rest_args.first().copied().unwrap_or(0);
                if obj_id == 0 {
                    "null".to_string()
                } else if let Some(s) = ctx.vm.heap.get_string(obj_id) {
                    s.to_string()
                } else if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get(obj_id) {
                    match data {
                        ArrayData::Char(c) => c.iter().map(|&ch| char::from_u32(ch as u32).unwrap_or('\u{FFFD}')).collect(),
                        ArrayData::Short(s) => s.iter().map(|&ch| char::from_u32((ch as u16) as u32).unwrap_or('\u{FFFD}')).collect(),
                        _ => format_arg(ctx.vm, ctx.shorty, rest_args),
                    }
                } else if let Ok(s_id) = crate::interp::invoke_instance_method(ctx.vm, obj_id, "toString", &[]) {
                    ctx.vm.heap.get_string(s_id as u32).unwrap_or("").to_string()
                } else {
                    let obj_class = match ctx.vm.heap.get(obj_id) {
                        Some(DalvikObject::Instance { class_name, .. }) => class_name.clone(),
                        _ => String::new(),
                    };
                    let clean_class = clean_class_name(&obj_class).to_string();
                    match crate::native::invoke_native(ctx.vm, &clean_class, "toString", "L", None, false, &[obj_id]) {
                        Ok(Some(s_id)) => ctx.vm.heap.get_string(s_id as u32).unwrap_or("").to_string(),
                        _ => format_arg(ctx.vm, ctx.shorty, rest_args),
                    }
                }
            } else {
                format_arg(ctx.vm, ctx.shorty, rest_args)
            };

            let mut current = String::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&str_id) = fields.get("value") {
                    if let Some(s) = ctx.vm.heap.get_string(str_id) {
                        current = s.to_string();
                    }
                }
            }
            current.push_str(&append_str);
            let new_str_id = ctx.vm.heap.alloc_string(&current);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), new_str_id);
            }
            Some(ctx.ok_val(this_id as u64))
        }
        ("java/lang/StringBuilder", "insert") | ("java/lang/StringBuffer", "insert") => {
            let this_id = ctx.arg(0);
            let offset = ctx.arg(1) as i32;
            let cur_len = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("value").and_then(|&sid| ctx.vm.heap.get_string(sid)).map(|s| s.encode_utf16().count() as i32).unwrap_or(0)
            } else {
                0
            };
            if offset < 0 || offset > cur_len {
                return Some(Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", offset)));
            }
            let offset = offset as usize;
            let rest_args = if ctx.args.len() > 2 { &ctx.args[2..] } else { &[] };
            let param_char = ctx.shorty.chars().nth(2).unwrap_or('L');
            let insert_str = if param_char == 'L' {
                let obj_id = rest_args.first().copied().unwrap_or(0);
                if obj_id == 0 {
                    "null".to_string()
                } else if let Some(s) = ctx.vm.heap.get_string(obj_id) {
                    s.to_string()
                } else if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get(obj_id) {
                    match data {
                        ArrayData::Char(c) => c.iter().map(|&ch| char::from_u32(ch as u32).unwrap_or('\u{FFFD}')).collect(),
                        ArrayData::Short(s) => s.iter().map(|&ch| char::from_u32((ch as u16) as u32).unwrap_or('\u{FFFD}')).collect(),
                        _ => format_arg(ctx.vm, &format!("L{}", param_char), rest_args),
                    }
                } else if let Ok(s_id) = crate::interp::invoke_instance_method(ctx.vm, obj_id, "toString", &[]) {
                    ctx.vm.heap.get_string(s_id as u32).unwrap_or("").to_string()
                } else {
                    format_arg(ctx.vm, &format!("L{}", param_char), rest_args)
                }
            } else {
                format_arg(ctx.vm, &format!("L{}", param_char), rest_args)
            };

            let mut current = String::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&str_id) = fields.get("value") {
                    if let Some(s) = ctx.vm.heap.get_string(str_id) {
                        current = s.to_string();
                    }
                }
            }
            let mut chars: Vec<u16> = current.encode_utf16().collect();
            let ins_chars: Vec<u16> = insert_str.encode_utf16().collect();
            let off = offset.min(chars.len());
            chars.splice(off..off, ins_chars);
            let new_str = String::from_utf16_lossy(&chars);
            let new_str_id = ctx.vm.heap.alloc_string(&new_str);
            let class_name = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => Some(class_name.clone()),
                _ => None,
            };
            if let Some(cname) = &class_name {
                if let Some(slot) = ctx.vm.get_or_compute_field_slot(cname, "value") {
                    ctx.vm.heap.set_slot(this_id, slot as usize, new_str_id);
                }
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), new_str_id);
            }
            Some(ctx.ok_val(this_id as u64))
        }
        ("java/lang/StringBuilder", "length") | ("java/lang/StringBuffer", "length") => {
            let this_id = ctx.arg(0);
            let len = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&str_id) = fields.get("value") {
                    ctx.vm.heap.get_string(str_id).map(|s| s.encode_utf16().count()).unwrap_or(0)
                } else {
                    0
                }
            } else {
                0
            };
            Some(ctx.ok_val(len as u64))
        }
        ("java/lang/StringBuilder", "getChars") | ("java/lang/StringBuffer", "getChars") => {
            let this_id = ctx.arg(0);
            let src_begin = ctx.arg(1) as usize;
            let src_end = ctx.arg(2) as usize;
            let dst_id = ctx.arg(3);
            let dst_begin = ctx.arg(4) as usize;
            let s = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&str_id) = fields.get("value") {
                    ctx.vm.heap.get_string(str_id).unwrap_or("").to_string()
                } else {
                    String::new()
                }
            } else {
                String::new()
            };
            let chars: Vec<u16> = s.encode_utf16().collect();
            if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get_mut(dst_id) {
                let count = if src_end >= src_begin { src_end - src_begin } else { 0 };
                match data {
                    ArrayData::Char(dst) => {
                        for i in 0..count {
                            if src_begin + i < chars.len() && dst_begin + i < dst.len() {
                                dst[dst_begin + i] = chars[src_begin + i];
                            }
                        }
                    }
                    ArrayData::Short(dst) => {
                        for i in 0..count {
                            if src_begin + i < chars.len() && dst_begin + i < dst.len() {
                                dst[dst_begin + i] = chars[src_begin + i] as i16;
                            }
                        }
                    }
                    _ => {}
                }
            }
            Some(ctx.ok_void())
        }
        ("java/lang/StringBuilder", "setLength") | ("java/lang/StringBuffer", "setLength") => {
            let this_id = ctx.arg(0);
            let new_len = ctx.arg(1) as usize;
            let mut s = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&str_id) = fields.get("value") {
                    ctx.vm.heap.get_string(str_id).unwrap_or("").to_string()
                } else {
                    String::new()
                }
            } else {
                String::new()
            };
            let chars: Vec<u16> = s.encode_utf16().collect();
            if new_len < chars.len() {
                s = String::from_utf16_lossy(&chars[..new_len]);
            } else if new_len > chars.len() {
                let mut extended = chars;
                extended.resize(new_len, 0);
                s = String::from_utf16_lossy(&extended);
            }
            let str_id = ctx.vm.heap.alloc_string(&s);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), str_id);
            }
            Some(ctx.ok_void())
        }
        ("java/lang/StringBuilder", "charAt") | ("java/lang/StringBuffer", "charAt") => {
            let this_id = ctx.arg(0);
            let index = ctx.arg(1) as usize;
            let ch = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&str_id) = fields.get("value") {
                    ctx.vm.heap.get_string(str_id)
                        .and_then(|s| s.encode_utf16().nth(index))
                        .unwrap_or(0)
                } else {
                    0
                }
            } else {
                0
            };
            Some(ctx.ok_val(ch as u64))
        }
        ("java/lang/StringBuilder", "toString") | ("java/lang/StringBuffer", "toString") => {
            let this_id = ctx.arg(0);
            let mut result_id = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&str_id) = fields.get("value") {
                    result_id = str_id;
                }
            }
            if result_id == 0 {
                result_id = ctx.vm.heap.alloc_string("");
            }
            Some(ctx.ok_val(result_id as u64))
        }

        ("java/lang/String", "<init>") => {
            let this_id = ctx.arg(0);
            let init_str = if ctx.args.len() == 1 {
                String::new()
            } else if ctx.args.len() == 2 {
                let arg1 = ctx.args[1];
                match ctx.vm.heap.get(arg1) {
                    Some(DalvikObject::String(s)) => s.clone(),
                    Some(DalvikObject::Instance { class_name, fields }) if class_name == "Ljava/lang/String;" => {
                        fields.get("value").and_then(|&vid| ctx.vm.heap.get_string(vid)).unwrap_or("").to_string()
                    }
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        let u8_vec: Vec<u8> = b.iter().map(|&x| x as u8).collect();
                        String::from_utf8_lossy(&u8_vec).into_owned()
                    }
                    Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => {
                        c.iter().map(|&ch| char::from_u32(ch as u32).unwrap_or('\u{FFFD}')).collect()
                    }
                    Some(DalvikObject::Array { data: ArrayData::Short(s), .. }) => {
                        s.iter().map(|&ch| char::from_u32((ch as u16) as u32).unwrap_or('\u{FFFD}')).collect()
                    }
                    _ => String::new(),
                }
            } else if ctx.args.len() == 3 {
                let arg1 = ctx.args[1];
                match ctx.vm.heap.get(arg1) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        let u8_vec: Vec<u8> = b.iter().map(|&x| x as u8).collect();
                        String::from_utf8_lossy(&u8_vec).into_owned()
                    }
                    Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => {
                        c.iter().map(|&ch| char::from_u32(ch as u32).unwrap_or('\u{FFFD}')).collect()
                    }
                    Some(DalvikObject::Array { data: ArrayData::Short(s), .. }) => {
                        s.iter().map(|&ch| char::from_u32((ch as u16) as u32).unwrap_or('\u{FFFD}')).collect()
                    }
                    _ => String::new(),
                }
            } else if ctx.args.len() == 4 {
                let (arr_arg, offset, count) = if let Some(DalvikObject::Array { .. }) = ctx.vm.heap.get(ctx.args[1]) {
                    (ctx.args[1], ctx.args[2] as usize, ctx.args[3] as usize)
                } else {
                    (ctx.args[3], ctx.args[1] as usize, ctx.args[2] as usize)
                };
                match ctx.vm.heap.get(arr_arg) {
                    Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
                        chars
                            .iter()
                            .skip(offset)
                            .take(count)
                            .map(|&c| char::from_u32(c as u32).unwrap_or('\u{FFFD}'))
                            .collect()
                    }
                    Some(DalvikObject::Array { data: ArrayData::Short(s), .. }) => {
                        s
                            .iter()
                            .skip(offset)
                            .take(count)
                            .map(|&c| char::from_u32((c as u16) as u32).unwrap_or('\u{FFFD}'))
                            .collect()
                    }
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        let end = (offset + count).min(b.len());
                        if offset < b.len() {
                            let u8_vec: Vec<u8> = b[offset..end].iter().map(|&x| x as u8).collect();
                            String::from_utf8_lossy(&u8_vec).into_owned()
                        } else {
                            String::new()
                        }
                    }
                    _ => String::new(),
                }
            } else if ctx.args.len() >= 5 {
                let arg1 = ctx.args[1];
                let offset = ctx.args[2] as usize;
                let count = ctx.args[3] as usize;
                match ctx.vm.heap.get(arg1) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        let end = (offset + count).min(b.len());
                        if offset < b.len() {
                            let u8_vec: Vec<u8> = b[offset..end].iter().map(|&x| x as u8).collect();
                            String::from_utf8_lossy(&u8_vec).into_owned()
                        } else {
                            String::new()
                        }
                    }
                    _ => String::new(),
                }
            } else {
                String::new()
            };
            let str_id = ctx.vm.heap.alloc_string(&init_str);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), str_id);
            }
            Some(ctx.ok_void())
        }
        ("java/lang/String", "getChars") | ("java/lang/String", "_getChars") => {
            let this_id = ctx.arg(0);
            let src_begin = ctx.arg(1) as usize;
            let src_end = ctx.arg(2) as usize;
            let dst_id = ctx.arg(3);
            let dst_begin = ctx.arg(4) as usize;
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("").to_string();
            let chars: Vec<u16> = s.encode_utf16().collect();
            if let Some(DalvikObject::Array { data: ArrayData::Char(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                let count = if src_end >= src_begin { src_end - src_begin } else { 0 };
                for i in 0..count {
                    if src_begin + i < chars.len() && dst_begin + i < dst.len() {
                        dst[dst_begin + i] = chars[src_begin + i];
                    }
                }
            }
            Some(ctx.ok_void())
        }
        ("java/lang/String", "valueOf") => {
            if ctx.sig == Some("([C)Ljava/lang/String;") || (ctx.shorty == "LL" && ctx.args.len() == 1) {
                let arr_id = ctx.arg(0);
                if arr_id == 0 {
                    let id = ctx.vm.heap.alloc_string("null");
                    return Some(ctx.ok_val(id as u64));
                }
                if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get(arr_id) {
                    let s: String = match data {
                        ArrayData::Char(c) => c.iter().map(|&ch| char::from_u32(ch as u32).unwrap_or('\u{FFFD}')).collect(),
                        ArrayData::Short(s) => s.iter().map(|&ch| char::from_u32((ch as u16) as u32).unwrap_or('\u{FFFD}')).collect(),
                        ArrayData::Byte(b) => {
                            let u8_vec: Vec<u8> = b.iter().map(|&x| x as u8).collect();
                            String::from_utf8_lossy(&u8_vec).into_owned()
                        }
                        _ => String::new(),
                    };
                    let id = ctx.vm.heap.alloc_string(&s);
                    return Some(ctx.ok_val(id as u64));
                }
            }
            if ctx.sig == Some("([CII)Ljava/lang/String;") || (ctx.shorty == "LLII" && ctx.args.len() >= 3) {
                let arr_id = ctx.arg(0);
                let offset = ctx.arg(1) as usize;
                let count = ctx.arg(2) as usize;
                let s: String = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data, .. }) => match data {
                        ArrayData::Char(c) => c.iter().skip(offset).take(count).map(|&ch| char::from_u32(ch as u32).unwrap_or('\u{FFFD}')).collect(),
                        ArrayData::Short(s) => s.iter().skip(offset).take(count).map(|&ch| char::from_u32((ch as u16) as u32).unwrap_or('\u{FFFD}')).collect(),
                        ArrayData::Byte(b) => {
                            let end = (offset + count).min(b.len());
                            if offset < b.len() {
                                let u8_vec: Vec<u8> = b[offset..end].iter().map(|&x| x as u8).collect();
                                String::from_utf8_lossy(&u8_vec).into_owned()
                            } else {
                                String::new()
                            }
                        }
                        _ => String::new(),
                    },
                    _ => String::new(),
                };
                let id = ctx.vm.heap.alloc_string(&s);
                return Some(ctx.ok_val(id as u64));
            }
            if ctx.shorty == "LL" || ctx.shorty.starts_with("LL") {
                let obj_id = ctx.arg(0);
                if obj_id == 0 {
                    let id = ctx.vm.heap.alloc_string("null");
                    return Some(ctx.ok_val(id as u64));
                }
                if let Some(DalvikObject::String(_)) = ctx.vm.heap.get(obj_id) {
                    return Some(ctx.ok_val(obj_id as u64));
                }
                if let Some(DalvikObject::Instance { class_name, fields }) = ctx.vm.heap.get(obj_id) {
                    if class_name == "Ljava/lang/String;" {
                        if let Some(&vid) = fields.get("value") {
                            return Some(ctx.ok_val(vid as u64));
                        }
                    }
                }
                if let Ok(res_id) = crate::interp::invoke_instance_method(ctx.vm, obj_id, "toString", &[]) {
                    return Some(ctx.ok_val(res_id));
                }
            }
            let text = format_arg(ctx.vm, ctx.shorty, ctx.args);
            let id = ctx.vm.heap.alloc_string(&text);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "toString") => {
            let this_id = ctx.this();
            Some(ctx.ok_val(this_id as u64))
        }
        ("java/lang/String", "format") => {
            let (fmt_id, varargs_id) = if ctx.args.len() >= 3 && ctx.vm.heap.get_string(ctx.args[0]).is_none() {
                (ctx.args[1], ctx.args[2])
            } else {
                (ctx.args[0], ctx.args.get(1).copied().unwrap_or(0))
            };
            let fmt_str = ctx.vm.heap.get_string(fmt_id).unwrap_or("").to_string();
            let mut arg_strings = Vec::new();
            if let Some(DalvikObject::Array { data: ArrayData::Object(obj_ids), .. }) = ctx.vm.heap.get(varargs_id) {
                let ids = obj_ids.clone();
                for oid in ids {
                    if oid == 0 {
                        arg_strings.push("null".to_string());
                    } else if let Some(s) = ctx.vm.heap.get_string(oid) {
                        arg_strings.push(s.to_string());
                    } else if let Ok(s_id) = crate::interp::invoke_instance_method(ctx.vm, oid, "toString", &[]) {
                        arg_strings.push(ctx.vm.heap.get_string(s_id as u32).unwrap_or("").to_string());
                    } else {
                        arg_strings.push(format_arg(ctx.vm, "L", &[oid]));
                    }
                }
            }
            let formatted = java_format(&fmt_str, &arg_strings);
            let id = ctx.vm.heap.alloc_string(&formatted);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "length") => {
            let this_id = ctx.arg(0);
            let len = ctx.vm.heap.get_string(this_id).map(|s| s.len()).unwrap_or(0);
            Some(ctx.ok_val(len as u64))
        }
        ("java/lang/String", "charAt") => {
            let this_id = ctx.arg(0);
            let idx = ctx.arg(1) as usize;
            let ch = ctx
                .vm
                .heap
                .get_string(this_id)
                .and_then(|s| s.chars().nth(idx))
                .unwrap_or('\0') as u32;
            Some(ctx.ok_val(ch as u64))
        }
        ("java/lang/String", "codePointAt") => {
            let this_id = ctx.arg(0);
            let idx = ctx.arg(1) as usize;
            let cp = ctx
                .vm
                .heap
                .get_string(this_id)
                .and_then(|s| s.chars().nth(idx))
                .map(|c| c as u32)
                .unwrap_or(0);
            Some(ctx.ok_val(cp as u64))
        }
        ("java/lang/String", "equals") => {
            let a_id = ctx.arg(0);
            let b_id = ctx.arg(1);
            let eq = match (ctx.vm.heap.get_string(a_id), ctx.vm.heap.get_string(b_id)) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            };
            Some(ctx.ok_bool(eq))
        }
        ("java/lang/String", "hashCode") => {
            let this_id = ctx.arg(0);
            let h = match ctx.vm.heap.get_string(this_id) {
                Some(s) => {
                    let mut hash: i32 = 0;
                    for ch in s.encode_utf16() {
                        hash = hash.wrapping_mul(31).wrapping_add(ch as i32);
                    }
                    hash as u32
                }
                None => 0,
            };
            Some(ctx.ok_val(h as u64))
        }
        ("java/lang/String", "isEmpty") => {
            let this_id = ctx.arg(0);
            let empty = ctx
                .vm
                .heap
                .get_string(this_id)
                .map(|s| s.is_empty())
                .unwrap_or(true);
            Some(ctx.ok_bool(empty))
        }
        ("java/lang/String", "startsWith") => {
            let this_id = ctx.arg(0);
            let prefix_id = ctx.arg(1);
            let matches = match (
                ctx.vm.heap.get_string(this_id),
                ctx.vm.heap.get_string(prefix_id),
            ) {
                (Some(s), Some(pre)) => s.starts_with(pre),
                _ => false,
            };
            Some(ctx.ok_bool(matches))
        }
        ("java/lang/String", "endsWith") => {
            let this_id = ctx.arg(0);
            let suffix_id = ctx.arg(1);
            let matches = match (
                ctx.vm.heap.get_string(this_id),
                ctx.vm.heap.get_string(suffix_id),
            ) {
                (Some(s), Some(suf)) => s.ends_with(suf),
                _ => false,
            };
            Some(ctx.ok_bool(matches))
        }
        ("java/lang/String", "substring") => {
            let this_id = ctx.arg(0);
            let start = ctx.arg(1) as usize;
            let end = if ctx.args.len() > 2 {
                ctx.args[2] as usize
            } else {
                usize::MAX
            };
            let sub = match ctx.vm.heap.get_string(this_id) {
                Some(s) => {
                    let chars: Vec<char> = s.chars().collect();
                    let end_clamped = end.min(chars.len());
                    if start <= end_clamped {
                        chars[start..end_clamped].iter().collect()
                    } else {
                        String::new()
                    }
                }
                None => String::new(),
            };
            let id = ctx.vm.heap.alloc_string(&sub);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "getBytes") => {
            let this_id = ctx.arg(0);
            let bytes = to_i8_vec(ctx.vm.heap.get_string(this_id).unwrap_or("").as_bytes());
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(bytes),
            });
            Some(ctx.ok_val(arr_id as u64))
        }
        ("java/lang/String", "trim") => {
            let this_id = ctx.arg(0);
            let trimmed = ctx
                .vm
                .heap
                .get_string(this_id)
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            let id = ctx.vm.heap.alloc_string(&trimmed);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "toLowerCase") => {
            let this_id = ctx.arg(0);
            let lower = ctx
                .vm
                .heap
                .get_string(this_id)
                .map(|s| s.to_lowercase())
                .unwrap_or_default();
            let id = ctx.vm.heap.alloc_string(&lower);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "toUpperCase") => {
            let this_id = ctx.arg(0);
            let upper = ctx
                .vm
                .heap
                .get_string(this_id)
                .map(|s| s.to_uppercase())
                .unwrap_or_default();
            let id = ctx.vm.heap.alloc_string(&upper);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "replace") => {
            let this_id = ctx.arg(0);
            let from_id = ctx.arg(1);
            let to_id = ctx.arg(2);
            let res = if let Some(s) = ctx.vm.heap.get_string(this_id) {
                let is_char_overload = ctx.shorty.chars().nth(2) == Some('C');
                let from_str = if is_char_overload {
                    char::from_u32(from_id).map(|c| c.to_string()).unwrap_or_default()
                } else {
                    ctx.vm.heap.get_string(from_id).unwrap_or("").to_string()
                };
                let to_str = if is_char_overload {
                    char::from_u32(to_id).map(|c| c.to_string()).unwrap_or_default()
                } else {
                    ctx.vm.heap.get_string(to_id).unwrap_or("").to_string()
                };
                s.replace(from_str.as_str(), to_str.as_str())
            } else {
                String::new()
            };
            let id = ctx.vm.heap.alloc_string(&res);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "replaceAll") => {
            let this_id = ctx.arg(0);
            let pattern_id = ctx.arg(1);
            let replacement_id = ctx.arg(2);
            let res = match (
                ctx.vm.heap.get_string(this_id),
                ctx.vm.heap.get_string(pattern_id),
            ) {
                (Some(s), Some(pattern)) => {
                    let replacement = ctx.vm.heap.get_string(replacement_id).unwrap_or("");
                    match regex::Regex::new(pattern) {
                        Ok(re) => re.replace_all(s, replacement).into_owned(),
                        Err(_) => s.to_string(),
                    }
                }
                _ => String::new(),
            };
            let id = ctx.vm.heap.alloc_string(&res);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/String", "indexOf") => {
            let this_id = ctx.arg(0);
            let target_id = ctx.arg(1);
            let start_pos = ctx.arg(2) as usize;
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("");
            let is_string_arg = ctx.shorty.as_bytes().get(1).copied() == Some(b'L');
            let sub: std::borrow::Cow<str> = if is_string_arg {
                ctx.vm
                    .heap
                    .get_string(target_id)
                    .map(std::borrow::Cow::Borrowed)
                    .unwrap_or(std::borrow::Cow::Borrowed(""))
            } else {
                std::borrow::Cow::Owned(
                    char::from_u32(target_id).map(|c| c.to_string()).unwrap_or_default(),
                )
            };
            let idx = if start_pos <= s.len() {
                s[start_pos..].find(sub.as_ref()).map(|i| (i + start_pos) as i32).unwrap_or(-1)
            } else {
                -1
            };
            Some(ctx.ok_val(idx as u32 as u64))
        }
        ("java/lang/String", "lastIndexOf") => {
            let this_id = ctx.arg(0);
            let target_id = ctx.arg(1);
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("");
            let is_string_arg = ctx.shorty.as_bytes().get(1).copied() == Some(b'L');
            let sub: std::borrow::Cow<str> = if is_string_arg {
                ctx.vm
                    .heap
                    .get_string(target_id)
                    .map(std::borrow::Cow::Borrowed)
                    .unwrap_or(std::borrow::Cow::Borrowed(""))
            } else {
                std::borrow::Cow::Owned(
                    char::from_u32(target_id).map(|c| c.to_string()).unwrap_or_default(),
                )
            };
            let idx = s.rfind(sub.as_ref()).map(|i| i as i32).unwrap_or(-1);
            Some(ctx.ok_val(idx as u32 as u64))
        }
        ("java/lang/String", "contains") => {
            let this_id = ctx.arg(0);
            let target_id = ctx.arg(1);
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("");
            let target = ctx.vm.heap.get_string(target_id).unwrap_or("");
            Some(ctx.ok_bool(s.contains(target)))
        }
        ("java/lang/String", "equalsIgnoreCase") => {
            let a_id = ctx.arg(0);
            let b_id = ctx.arg(1);
            let eq = match (ctx.vm.heap.get_string(a_id), ctx.vm.heap.get_string(b_id)) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                _ => false,
            };
            Some(ctx.ok_bool(eq))
        }
        ("java/lang/String", "compareTo") => {
            let a_id = ctx.arg(0);
            let b_id = ctx.arg(1);
            let cmp = match (ctx.vm.heap.get_string(a_id), ctx.vm.heap.get_string(b_id)) {
                (Some(a), Some(b)) => a.cmp(b) as i32,
                _ => 0,
            };
            Some(ctx.ok_val(cmp as u32 as u64))
        }
        ("java/lang/String", "matches") => {
            let this_id = ctx.arg(0);
            let regex_id = ctx.arg(1);
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("");
            let re_str = ctx.vm.heap.get_string(regex_id).unwrap_or("");
            let anchored = format!("^(?:{})$", re_str);
            match regex::Regex::new(&anchored) {
                Ok(re) => Some(ctx.ok_bool(re.is_match(s))),
                Err(e) => Some(Err(format!("java.util.regex.PatternSyntaxException: {}", e))),
            }
        }
        ("java/lang/String", "split") => {
            let this_id = ctx.arg(0);
            let delim_id = ctx.arg(1);
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("").to_string();
            let delim = ctx.vm.heap.get_string(delim_id).unwrap_or("");
            let limit = if ctx.args.len() > 2 { ctx.arg_i32(2) } else { 0 };
            let parts: Vec<String> = if delim.is_empty() {
                vec![s]
            } else if let Ok(re) = regex::Regex::new(delim) {
                if limit > 0 {
                    re.splitn(&s, limit as usize).map(|p| p.to_string()).collect()
                } else {
                    let mut list: Vec<String> = re.split(&s).map(|p| p.to_string()).collect();
                    if limit == 0 {
                        while list.last().map(|p| p.is_empty()).unwrap_or(false) {
                            list.pop();
                        }
                    }
                    list
                }
            } else {
                s.split(delim).map(|p| p.to_string()).collect()
            };
            let mut obj_ids = Vec::with_capacity(parts.len());
            for p in &parts {
                obj_ids.push(ctx.vm.heap.alloc_string(p));
            }
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "Ljava/lang/String;".to_string(),
                data: ArrayData::Object(obj_ids),
            });
            Some(ctx.ok_val(arr_id as u64))
        }
        ("java/lang/String", "toCharArray") => {
            let this_id = ctx.arg(0);
            let s = ctx.vm.heap.get_string(this_id).unwrap_or("");
            let chars: Vec<u16> = s.encode_utf16().collect();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "C".to_string(),
                data: ArrayData::Char(chars),
            });
            Some(ctx.ok_val(arr_id as u64))
        }
        _ => None,
    }
}
