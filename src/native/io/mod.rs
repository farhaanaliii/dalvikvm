pub mod file;

use crate::vm::{ArrayData, DalvikObject, Vm};
use super::common::{format_arg, get_file_path};
use super::context::NativeContext;

pub(crate) fn resolve_wrapped_stream(vm: &Vm, this_id: u32) -> (u32, Option<u32>) {
    let mut stream_id = this_id;
    while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
        if let Some(&handle) = fields.get("socket_handle") {
            return (stream_id, Some(handle));
        }

        if !fields.contains_key("buf") {
            if let Some(&in_id) = fields.get("in") {
                if in_id != 0 && in_id != stream_id {
                    stream_id = in_id;
                    continue;
                }
            }
        }

        break;
    }

    (stream_id, None)
}

fn stream_closed(vm: &Vm, id: u32) -> bool {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("closed").copied().unwrap_or(0) != 0,
        _ => false,
    }
}

fn check_stream_range(off: u32, len: u32, total: usize) -> Result<(usize, usize), String> {
    if (off as i32) < 0 || (len as i32) < 0 || off as i64 + len as i64 > total as i64 {
        return Err("java.lang.IndexOutOfBoundsException".to_string());
    }

    Ok((off as usize, len as usize))
}

pub(crate) fn read_stream_byte(vm: &mut Vm, id: u32) -> Option<i32> {
    let mut cur = id;
    loop {
        let (buf_id, pos, count, pb) = match vm.heap.get(cur) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let pb = match fields.get("pb_buf") {
                    Some(&pb_id) => {
                        let pb_pos = fields.get("pb_pos").copied().unwrap_or(0) as usize;

                        match vm.heap.get(pb_id) {
                            Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) if pb_pos < bytes.len() => Some((pb_id, pb_pos, bytes[pb_pos] as u8)),
                            _ => None,
                        }
                    }
                    None => None,
                };

                (fields.get("buf").copied().unwrap_or(0), fields.get("pos").copied().unwrap_or(0) as usize, fields.get("count").copied().unwrap_or(0) as usize, pb)
            }
            _ => return None,
        };

        if let Some((pb_id, pb_pos, byte)) = pb {
            let _ = pb_id;
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
                fields.insert("pb_pos".to_string(), (pb_pos + 1) as u32);
            }

            return Some(byte as i32);
        }

        if buf_id != 0 {
            let byte = match vm.heap.get(buf_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => {
                    let total = count.min(bytes.len());
                    if pos < total {
                        Some(bytes[pos] as u8)
                    } else {
                        None
                    }
                }
                _ => None,
            };

            return match byte {
                Some(b) => {
                    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
                        fields.insert("pos".to_string(), (pos + 1) as u32);
                    }

                    Some(b as i32)
                }
                None => Some(-1),
            };
        }

        let next = match vm.heap.get(cur) {
            Some(DalvikObject::Instance { fields, .. }) => fields.get("in").copied().unwrap_or(0),
            _ => 0,
        };

        if next == 0 || next == cur {
            return None;
        }

        cur = next;
    }
}

// Throwing write path shared by streams and writers. PrintStream and
// PrintWriter callers catch the error and set their trouble flag
// instead, matching the JDK split.
pub(crate) fn write_stream_bytes(vm: &mut Vm, id: u32, bytes: &[u8]) -> Result<(), String> {
    let mut cur = id;
    loop {
        let action = match vm.heap.get(cur) {
            Some(DalvikObject::Instance { fields, .. }) => {
                if let Some(&handle) = fields.get("socket_handle") {
                    (0, handle)
                } else if let Some(&buf_id) = fields.get("buf") {
                    match vm.heap.get(buf_id) {
                        Some(DalvikObject::Array { data: ArrayData::Byte(_), .. }) => (1, buf_id),
                        _ => (3, fields.get("out").copied().unwrap_or(0)),
                    }
                } else if let Some(path) = get_file_path(vm, cur) {
                    if !path.is_empty() {
                        (2, 0)
                    } else {
                        (3, fields.get("out").copied().unwrap_or(0))
                    }
                } else {
                    (3, fields.get("out").copied().unwrap_or(0))
                }
            }
            _ => return Ok(()),
        };

        match action {
            (0, handle) => {
                let arr_id = vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("B"), data: ArrayData::Byte(bytes.iter().map(|&b| b as i8).collect()) });
                let args = vec![0, arr_id, 0, bytes.len() as u32];
                crate::native::net::write_socket_stream(vm, handle, &args)?;

                return Ok(());
            }

            (1, buf_id) => {
                let mut new_len = 0;
                if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = vm.heap.get_mut(buf_id) {
                    dst.extend(bytes.iter().map(|&b| b as i8));
                    new_len = dst.len() as u32;
                }

                if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
                    fields.insert("count".to_string(), new_len);
                }

                return Ok(());
            }

            (2, _) => {
                let path = get_file_path(vm, cur).unwrap_or_default();
                use std::io::Write;

                let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path)
                    .map_err(|e| format!("java.io.IOException: {}: {}", path, e))?;
                f.write_all(bytes).map_err(|e| format!("java.io.IOException: {}: {}", path, e))?;

                return Ok(());
            }

            (3, next) => {
                if next == 0 || next == cur {
                    return Ok(());
                }

                cur = next;
            }
            _ => return Ok(()),
        }
    }
}

fn encode_text(text: &str, charset: &str) -> Vec<u8> {
    match charset {
        "ISO8859_1" | "ISO-8859-1" => text.chars().map(|c| if (c as u32) <= 0xff { c as u8 } else { b'?' }).collect(),
        "US-ASCII" => text.chars().map(|c| if (c as u32) < 0x80 { c as u8 } else { b'?' }).collect(),
        _ => text.as_bytes().to_vec(),
    }
}

fn decode_bytes(bytes: &[u8], charset: &str) -> String {
    match charset {
        "ISO8859_1" | "ISO-8859-1" => bytes.iter().map(|&b| b as char).collect(),
        "US-ASCII" => bytes.iter().map(|&b| if b < 0x80 { b as char } else { '\u{fffd}' }).collect(),
        _ => String::from_utf8_lossy(bytes).to_string(),
    }
}

fn canonical_encoding(name: &str) -> String {
    let squashed: String = name.chars().filter(|c| *c != '-' && *c != '_').flat_map(|c| c.to_uppercase()).collect();
    match squashed.as_str() {
        "UTF8" => "UTF8".to_string(),
        "ISO88591" => "ISO8859_1".to_string(),
        "USASCII" => "US-ASCII".to_string(),
        _ => name.to_string(),
    }
}

fn decode_mutf8(bytes: &[u8]) -> String {
    let mut units: Vec<u16> = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if b < 0x80 {
            units.push(b as u16);
            i += 1;
        } else if b & 0xe0 == 0xc0 && i + 1 < bytes.len() {
            units.push(((b as u16 & 0x1f) << 6) | (bytes[i + 1] as u16 & 0x3f));
            i += 2;
        } else if b & 0xf0 == 0xe0 && i + 2 < bytes.len() {
            units.push(((b as u16 & 0x0f) << 12) | ((bytes[i + 1] as u16 & 0x3f) << 6) | (bytes[i + 2] as u16 & 0x3f));
            i += 3;
        } else {
            units.push(0xfffd);
            i += 1;
        }
    }

    String::from_utf16_lossy(&units)
}

fn encode_mutf8(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for unit in text.encode_utf16() {
        if unit == 0 {
            out.push(0xc0);
            out.push(0x80);
        } else if unit < 0x80 {
            out.push(unit as u8);
        } else if unit < 0x800 {
            out.push(0xc0 | (unit >> 6) as u8);
            out.push(0x80 | (unit & 0x3f) as u8);
        } else {
            out.push(0xe0 | (unit >> 12) as u8);
            out.push(0x80 | ((unit >> 6) & 0x3f) as u8);
            out.push(0x80 | (unit & 0x3f) as u8);
        }
    }

    out
}

fn char_sequence_text(vm: &mut Vm, id: u32) -> String {
    if id == 0 {
        return "null".to_string();
    }

    if let Some(s) = vm.heap.get_string(id) {
        return s.to_string();
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(id) {
        if let Some(&value_id) = fields.get("value") {
            if let Some(s) = vm.heap.get_string(value_id) {
                return s.to_string();
            }
        }
    }

    if let Ok(s_id) = crate::interp::invoke_instance_method(vm, id, "toString", &[]) {
        if let Some(s) = vm.heap.get_string(s_id as u32) {
            return s.to_string();
        }
    }

    String::new()
}

fn deliver_text(vm: &mut Vm, id: u32, text: &str) -> Result<(), String> {
    let mut cur = id;
    loop {
        let step = match vm.heap.get(cur) {
            Some(DalvikObject::Instance { class_name, fields }) => {
                let clean = class_name.trim_start_matches('L').trim_end_matches(';');

                if clean == "java/io/StringWriter" {
                    (1, fields.get("buf").copied().unwrap_or(0), String::new())
                } else if clean == "java/io/OutputStreamWriter" || clean == "java/io/FileWriter" {
                    let charset = fields.get("charset").copied().unwrap_or(0);
                    let charset_name = if charset != 0 { vm.heap.get_string(charset).map(|s| s.to_string()).unwrap_or_default() } else { String::new() };

                    if let Some(&out_id) = fields.get("out") {
                        (2, out_id, charset_name)
                    } else {
                        (4, cur, charset_name)
                    }
                } else if clean == "java/io/PrintStream" {
                    (5, if fields.get("is_err").copied().unwrap_or(0) == 1 { 1 } else { 0 }, String::new())
                } else if let Some(&out_id) = fields.get("out") {
                    (3, out_id, String::new())
                } else if fields.contains_key("buf") {
                    (1, fields.get("buf").copied().unwrap_or(0), String::new())
                } else {
                    (0, 0, String::new())
                }
            }
            _ => (0, 0, String::new()),
        };

        match step {
            (1, buf_id, _) => {
                if buf_id != 0 {
                    if vm.heap.get(buf_id).map(|o| matches!(o, DalvikObject::String(_))).unwrap_or(false) {
                        let mut prev = vm.heap.get_string(buf_id).unwrap_or("").to_string();
                        prev.push_str(text);
                        let new_id = vm.heap.alloc_string(&prev);

                        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
                            fields.insert("buf".to_string(), new_id);
                        }
                    }
                }

                return Ok(());
            }

            (2, out_id, charset_name) => {
                let bytes = encode_text(text, &charset_name);
                return write_stream_bytes(vm, out_id, &bytes);
            }

            (3, next, _) => {
                if next == 0 || next == cur {
                    break;
                }

                cur = next;
            }

            (4, self_id, charset_name) => {
                let bytes = encode_text(text, &charset_name);
                return write_stream_bytes(vm, self_id, &bytes);
            }

            (5, is_err, _) => {
                if let Some(buf) = &mut vm.stdout_buffer {
                    buf.push_str(text);
                } else if is_err == 1 {
                    use std::io::Write;
                    eprint!("{}", text);
                    let _ = std::io::stderr().flush();
                } else {
                    use std::io::Write;
                    print!("{}", text);
                    let _ = std::io::stdout().flush();
                }

                return Ok(());
            }
            _ => break,
        }
    }

    if let Some(buf) = &mut vm.stdout_buffer {
        buf.push_str(text);
    } else {
        print!("{}", text);
    }

    Ok(())
}

fn set_trouble(vm: &mut Vm, id: u32) {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.insert("trouble".to_string(), 1);
    }
}

fn dos_write(ctx: &mut NativeContext, bytes: &[u8]) -> Result<(), String> {
    let this_id = ctx.this();
    let out_id = match ctx.vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("out").copied().unwrap_or(0),
        _ => 0,
    };

    if out_id != 0 {
        write_stream_bytes(ctx.vm, out_id, bytes)?;
    }

    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
        let size = fields.get("size").copied().unwrap_or(0);
        fields.insert("size".to_string(), size + bytes.len() as u32);
    }

    Ok(())
}

fn isr_fill(ctx: &mut NativeContext, this_id: u32) -> (u32, usize, usize) {
    let (units_id, dpos, eof, in_id, charset_name, own_buf) = match ctx.vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let cs = fields.get("charset").copied().unwrap_or(0);
            (fields.get("units").copied().unwrap_or(0), fields.get("dpos").copied().unwrap_or(0) as usize, fields.get("eof").copied().unwrap_or(0), fields.get("in").copied().unwrap_or(0), if cs != 0 { ctx.vm.heap.get_string(cs).map(|s| s.to_string()).unwrap_or_default() } else { String::new() }, fields.get("buf").copied().unwrap_or(0))
        }
        _ => (0, 0, 0, 0, String::new(), 0),
    };

    let mut units_len = match ctx.vm.heap.get(units_id) {
        Some(DalvikObject::Array { data: ArrayData::Char(u), .. }) => u.len(),
        _ => 0,
    };

    if dpos >= units_len && eof == 0 {
        let mut raw: Vec<u8> = Vec::new();
        if own_buf != 0 {
            let (pos, count) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (fields.get("pos").copied().unwrap_or(0) as usize, fields.get("count").copied().unwrap_or(0) as usize),
                _ => (0, 0),
            };

            if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(own_buf) {
                let total = count.min(b.len());
                if pos < total {
                    raw = b[pos..total].iter().map(|&x| x as u8).collect();
                }
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("pos".to_string(), count as u32);
            }
        } else if in_id != 0 {
            loop {
                match read_stream_byte(ctx.vm, in_id) {
                    Some(b) if b >= 0 => raw.push(b as u8),
                    _ => break,
                }
            }
        }

        if raw.is_empty() {
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("eof".to_string(), 1);
            }
        } else {
            let text = decode_bytes(&raw, &charset_name);
            let new_units: Vec<u16> = text.encode_utf16().collect();

            if let Some(DalvikObject::Array { data: ArrayData::Char(u), .. }) = ctx.vm.heap.get_mut(units_id) {
                u.extend_from_slice(&new_units);
                units_len = u.len();
            }
        }
    }

    (units_id, dpos, units_len)
}

fn dis_read_bytes(ctx: &mut NativeContext, n: usize) -> Result<Vec<u8>, String> {
    let this_id = ctx.this();
    let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);
    let mut out = Vec::with_capacity(n);

    for _ in 0..n {
        match read_stream_byte(ctx.vm, stream_id) {
            Some(b) if b >= 0 => out.push(b as u8),
            _ => return Err("java.io.EOFException".to_string()),
        }
    }

    Ok(out)
}

pub fn invoke(ctx: &mut NativeContext, sub: u8) -> Option<Result<Option<u64>, String>> {
    if sub == 1 {
        if let Some(res) = file::invoke(ctx) {
            return Some(res);
        }
    }

    match (ctx.class, ctx.method) {
        ("java/io/PrintStream", "println") | ("java/io/PrintWriter", "println") => {
            let this_id = ctx.this();
            let is_err = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("is_err").copied().unwrap_or(0) == 1
            } else {
                false
            };

            let text = if ctx.args.len() <= 1 {
                "".to_string()
            } else if ctx.shorty.starts_with("VL") || ctx.shorty == "L" {
                let obj_id = ctx.arg(1);
                if obj_id == 0 {
                    "null".to_string()
                } else if let Some(DalvikObject::String(s)) = ctx.vm.heap.get(obj_id) {
                    s.clone()
                } else if let Some(s) = ctx.vm.heap.get_string(obj_id) {
                    s.to_string()
                } else if let Ok(s_id) = crate::interp::invoke_instance_method(ctx.vm, obj_id, "toString", &[]) {
                    ctx.vm.heap.get_string(s_id as u32).unwrap_or("").to_string()
                } else {
                    format_arg(ctx.vm, ctx.shorty, ctx.rest_args(1))
                }
            } else {
                format_arg(ctx.vm, ctx.shorty, ctx.rest_args(1))
            };

            if ctx.class == "java/io/PrintWriter" {
                let has_out = matches!(ctx.vm.heap.get(this_id), Some(DalvikObject::Instance { fields, .. }) if fields.contains_key("out"));
                if has_out {
                    if deliver_text(ctx.vm, this_id, &format!("{text}\n")).is_err() { set_trouble(ctx.vm, this_id); }
                    return Some(Ok(None));
                }
            }

            if let Some(buf) = &mut ctx.vm.stdout_buffer {
                buf.push_str(&text);
                buf.push('\n');
            } else if is_err {
                eprintln!("{}", text);
            } else {
                println!("{}", text);
            }

            Some(Ok(None))
        }

        ("java/io/PrintStream", "print") | ("java/io/PrintWriter", "print") => {
            let this_id = ctx.this();
            let is_err = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("is_err").copied().unwrap_or(0) == 1
            } else {
                false
            };

            let text = if ctx.args.len() <= 1 {
                "".to_string()
            } else if ctx.shorty.starts_with("VL") || ctx.shorty == "L" {
                let obj_id = ctx.arg(1);
                if obj_id == 0 {
                    "null".to_string()
                } else if let Some(DalvikObject::String(s)) = ctx.vm.heap.get(obj_id) {
                    s.clone()
                } else if let Some(s) = ctx.vm.heap.get_string(obj_id) {
                    s.to_string()
                } else if let Ok(s_id) = crate::interp::invoke_instance_method(ctx.vm, obj_id, "toString", &[]) {
                    ctx.vm.heap.get_string(s_id as u32).unwrap_or("").to_string()
                } else {
                    format_arg(ctx.vm, ctx.shorty, ctx.rest_args(1))
                }
            } else {
                format_arg(ctx.vm, ctx.shorty, ctx.rest_args(1))
            };

            if ctx.class == "java/io/PrintWriter" {
                let has_out = matches!(ctx.vm.heap.get(this_id), Some(DalvikObject::Instance { fields, .. }) if fields.contains_key("out"));
                if has_out {
                    if deliver_text(ctx.vm, this_id, &text).is_err() { set_trouble(ctx.vm, this_id); }
                    return Some(Ok(None));
                }
            }

            if let Some(buf) = &mut ctx.vm.stdout_buffer {
                buf.push_str(&text);
            } else if is_err {
                use std::io::Write;
                eprint!("{}", text);
                let _ = std::io::stderr().flush();
            } else {
                use std::io::Write;
                print!("{}", text);
                let _ = std::io::stdout().flush();
            }

            Some(Ok(None))
        }

        ("java/io/InputStream", "<init>") | ("java/io/ByteArrayInputStream", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() > 1 {
                let buf_id = ctx.arg(1);
                let total = if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get(buf_id) {
                    data.len() as u32
                } else {
                    0
                };

                let (pos, count) = if ctx.args.len() >= 4 {
                    let off = (ctx.arg(2) as i32).max(0) as u32;
                    let len = (ctx.arg(3) as i32).max(0) as u32;
                    let pos = off.min(total);
                    let count = pos.saturating_add(len).min(total);

                    (pos, count)
                } else {
                    (0, total)
                };

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("buf".to_string(), buf_id);
                    fields.insert("pos".to_string(), pos);
                    fields.insert("count".to_string(), count);
                    fields.insert("mark".to_string(), pos);
                }
            }

            Some(Ok(None))
        }

        (c, "mark") if c.ends_with("InputStream") => {
            let this_id = ctx.this();
            let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(stream_id) {
                let pos = fields.get("pos").copied().unwrap_or(0);
                fields.insert("mark".to_string(), pos);
            }

            Some(Ok(None))
        }

        (c, "markSupported") if c.ends_with("InputStream") => {
            let this_id = ctx.this();
            let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);
            let supported = matches!(ctx.vm.heap.get(stream_id), Some(DalvikObject::Instance { fields, .. }) if fields.contains_key("buf"));

            Some(Ok(Some(if supported { 1 } else { 0 })))
        }

        (c, "reset") if c.ends_with("InputStream") => {
            let this_id = ctx.this();
            let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);
            let is_buf = matches!(ctx.vm.heap.get(stream_id), Some(DalvikObject::Instance { fields, .. }) if fields.contains_key("buf"));

            if !is_buf {
                return Some(Err("java.io.IOException: mark/reset not supported".to_string()));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(stream_id) {
                let mark = fields.get("mark").copied().unwrap_or(0);
                fields.insert("pos".to_string(), mark);
            }

            Some(Ok(None))
        }

        ("java/io/PushbackInputStream", "<init>") => {
            let this_id = ctx.this();
            let in_id = ctx.arg(1);
            let pb_id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("B"), data: ArrayData::Byte(Vec::new()) });

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("in".to_string(), in_id);
                fields.insert("pb_buf".to_string(), pb_id);
                fields.insert("pb_pos".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/PushbackInputStream", "unread") => {
            let this_id = ctx.this();
            let bytes: Vec<i8> = if ctx.args.len() >= 4 {
                let arr_id = ctx.arg(1);
                let off = ctx.arg(2) as usize;
                let len = ctx.arg(3) as usize;

                let total = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };

                let (off, len) = match check_stream_range(off as u32, len as u32, total) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };

                match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b[off..off + len].to_vec(),
                    _ => Vec::new(),
                }
            } else if ctx.args.len() == 3 {
                let arr_id = ctx.arg(1);
                match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.clone(),
                    _ => Vec::new(),
                }
            } else {
                vec![ctx.arg(1) as u8 as i8]
            };

            let pb_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("pb_buf").copied().unwrap_or(0),
                _ => 0,
            };

            if pb_id != 0 {
                let mut rest: Vec<i8> = Vec::new();
                let mut pos = 0usize;

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    pos = fields.get("pb_pos").copied().unwrap_or(0) as usize;
                }

                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(pb_id) {
                    rest = b[pos.min(b.len())..].to_vec();
                }

                let mut merged = bytes;
                merged.extend_from_slice(&rest);

                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(pb_id) {
                    *b = merged;
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("pb_pos".to_string(), 0);
                }
            }

            Some(Ok(None))
        }

        ("java/io/PushbackInputStream", "read") => {
            let this_id = ctx.this();
            if ctx.args.len() == 1 {
                return Some(Ok(Some(read_stream_byte(ctx.vm, this_id).map(|b| if b < 0 { 0xffffffff } else { b as u64 }).unwrap_or(0xffffffff))));
            }

            let dst_id = ctx.arg(1);
            let (off, len) = if ctx.args.len() >= 4 {
                (ctx.arg(2) as usize, ctx.arg(3) as usize)
            } else {
                let dst_len = match ctx.vm.heap.get(dst_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                    _ => 0,
                };

                (0, dst_len)
            };

            if len == 0 {
                return Some(Ok(Some(0)));
            }

            let mut n = 0usize;
            while n < len {
                match read_stream_byte(ctx.vm, this_id) {
                    Some(b) if b >= 0 => {
                        if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                            if off + n < dst.len() {
                                dst[off + n] = b as i8;
                            }
                        }

                        n += 1;
                    }
                    _ => break,
                }
            }

            if n == 0 {
                return Some(Ok(Some(0xffffffff)));
            }

            Some(Ok(Some(n as u64)))
        }

        ("java/io/SequenceInputStream", "<init>") => {
            let this_id = ctx.this();
            let first = ctx.arg(1);
            let second = ctx.arg(2);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("in".to_string(), first);
                fields.insert("in2".to_string(), second);
                fields.insert("switched".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/SequenceInputStream", "read") => {
            let this_id = ctx.this();
            let (cur, second, switched) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (fields.get("in").copied().unwrap_or(0), fields.get("in2").copied().unwrap_or(0), fields.get("switched").copied().unwrap_or(0)),
                _ => (0, 0, 0),
            };

            let mut byte = read_stream_byte(ctx.vm, cur);
            if (byte.is_none() || byte == Some(-1)) && switched == 0 && second != 0 {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("in".to_string(), second);
                    fields.insert("switched".to_string(), 1);
                }

                byte = read_stream_byte(ctx.vm, second);
            }

            if ctx.args.len() == 1 {
                return Some(Ok(Some(byte.map(|b| if b < 0 { 0xffffffff } else { b as u64 }).unwrap_or(0xffffffff))));
            }

            let dst_id = ctx.arg(1);
            let (off, len) = if ctx.args.len() >= 4 {
                (ctx.arg(2) as usize, ctx.arg(3) as usize)
            } else {
                let dst_len = match ctx.vm.heap.get(dst_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                    _ => 0,
                };

                (0, dst_len)
            };

            if len == 0 {
                return Some(Ok(Some(0)));
            }

            let mut n = 0usize;
            let mut cur_byte = byte;

            while n < len {
                match cur_byte {
                    Some(b) if b >= 0 => {
                        if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                            if off + n < dst.len() {
                                dst[off + n] = b as i8;
                            }
                        }

                        n += 1;
                        let (c2, s2, sw2) = match ctx.vm.heap.get(this_id) {
                            Some(DalvikObject::Instance { fields, .. }) => (fields.get("in").copied().unwrap_or(0), fields.get("in2").copied().unwrap_or(0), fields.get("switched").copied().unwrap_or(0)),
                            _ => (0, 0, 0),
                        };

                        cur_byte = read_stream_byte(ctx.vm, c2);
                        if (cur_byte.is_none() || cur_byte == Some(-1)) && sw2 == 0 && s2 != 0 {
                            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                                fields.insert("in".to_string(), s2);
                                fields.insert("switched".to_string(), 1);
                            }

                            cur_byte = read_stream_byte(ctx.vm, s2);
                        }
                    }
                    _ => break,
                }
            }

            if n == 0 {
                return Some(Ok(Some(0xffffffff)));
            }

            Some(Ok(Some(n as u64)))
        }

        (c, "read") if c.ends_with("InputStream") => {
            let this_id = ctx.this();
            let (stream_id, socket_handle) = resolve_wrapped_stream(ctx.vm, this_id);
            if stream_closed(ctx.vm, this_id) || stream_closed(ctx.vm, stream_id) {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            if let Some(handle) = socket_handle {
                let args = ctx.args.to_vec();
                return Some(crate::native::net::read_socket_stream(ctx.vm, handle, &args));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;

                if ctx.args.len() == 1 {
                    if let Some(DalvikObject::Array {
                        data: ArrayData::Byte(bytes),
                        ..
                    }) = ctx.vm.heap.get(buf_id)
                    {
                        let total = count.min(bytes.len());
                        if pos < total {
                            let b = (bytes[pos] as u8) as u64;
                            if let Some(DalvikObject::Instance { fields: f2, .. }) =
                                ctx.vm.heap.get_mut(stream_id)
                            {
                                f2.insert("pos".to_string(), (pos + 1) as u32);
                            }

                            return Some(Ok(Some(b)));
                        }
                    }

                    return Some(Ok(Some(0xffffffff)));
                } else {
                    let dst_id = ctx.arg(1);
                    let dst_total = match ctx.vm.heap.get(dst_id) {
                        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                        _ => return Some(Err("java.lang.NullPointerException".to_string())),
                    };

                    let (off, len) = if ctx.args.len() >= 4 {
                        match check_stream_range(ctx.arg(2), ctx.arg(3), dst_total) {
                            Ok(v) => v,
                            Err(e) => return Some(Err(e)),
                        }
                    } else {
                        let dst_len = if let Some(DalvikObject::Array {
                            data: ArrayData::Byte(b),
                            ..
                        }) = ctx.vm.heap.get(dst_id)
                        {
                            b.len()
                        } else {
                            0
                        };

                        (0, dst_len)
                    };

                    if len == 0 {
                        return Some(Ok(Some(0)));
                    }

                    let src_bytes = if let Some(DalvikObject::Array {
                        data: ArrayData::Byte(bytes),
                        ..
                    }) = ctx.vm.heap.get(buf_id)
                    {
                        bytes.clone()
                    } else {
                        Vec::new()
                    };

                    let total = count.min(src_bytes.len());
                    if pos >= total {
                        return Some(Ok(Some(0xffffffff)));
                    }

                    let avail = total - pos;
                    let to_read = len.min(avail);
                    let mut actual = 0;

                    if let Some(DalvikObject::Array {
                        data: ArrayData::Byte(dst_bytes),
                        ..
                    }) = ctx.vm.heap.get_mut(dst_id)
                    {
                        let dst_end = (off + to_read).min(dst_bytes.len());
                        actual = dst_end.saturating_sub(off);
                        dst_bytes[off..off + actual].copy_from_slice(&src_bytes[pos..pos + actual]);
                    }

                    if actual > 0 {
                        if let Some(DalvikObject::Instance { fields: f2, .. }) =
                            ctx.vm.heap.get_mut(stream_id)
                        {
                            f2.insert("pos".to_string(), (pos + actual) as u32);
                        }

                        return Some(Ok(Some(actual as u64)));
                    }

                    return Some(Ok(Some(0)));
                }
            }

            Some(Ok(Some(0xffffffff)))
        }

        (c, "available") if c.ends_with("InputStream") => {
            let this_id = ctx.this();
            let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;
                let avail = count.saturating_sub(pos) as u64;

                return Some(Ok(Some(avail)));
            }

            Some(Ok(Some(0)))
        }

        (c, "skip") if c.ends_with("InputStream") => {
            let this_id = ctx.this();
            let n = if ctx.args.len() > 2 {
                let low = ctx.arg(1) as u64;
                let high = ctx.arg(2) as u64;

                (low | (high << 32)) as usize
            } else {
                ctx.arg(1) as usize
            };

            let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;
                let avail = count.saturating_sub(pos);
                let actual = n.min(avail);

                if let Some(DalvikObject::Instance { fields: f2, .. }) = ctx.vm.heap.get_mut(stream_id)
                {
                    f2.insert("pos".to_string(), (pos + actual) as u32);
                }

                return Some(Ok(Some(actual as u64)));
            }

            Some(Ok(Some(0)))
        }

        (c, "close")
            if c.ends_with("InputStream")
                || c.ends_with("OutputStream")
                || c.ends_with("Reader")
                || c.ends_with("Writer") =>
        {
            let this_id = ctx.this();
            let mut cur = this_id;
            for _ in 0..32 {
                let (handle, next) = match ctx.vm.heap.get(cur) {
                    Some(DalvikObject::Instance { fields, .. }) => (
                        fields.get("socket_handle").copied(),
                        fields.get("in").copied().filter(|&v| v != 0 && v != cur)
                            .or_else(|| fields.get("out").copied().filter(|&v| v != 0 && v != cur)),
                    ),
                    _ => (None, None),
                };

                if let Some(handle) = handle {
                    crate::native::net::close_socket_handle(handle);
                }

                ctx.vm.open_files.remove(&cur);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(cur) {
                    fields.insert("closed".to_string(), 1);
                }

                match next {
                    Some(next_id) => cur = next_id,
                    None => break,
                }
            }

            Some(Ok(None))
        }

        (c, "<init>")
            if c.ends_with("BufferedInputStream")
                || c.ends_with("FilterInputStream")
                || c.ends_with("DataInputStream") =>
        {
            let this_id = ctx.this();
            if ctx.args.len() > 1 {
                let in_id = ctx.arg(1);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("in".to_string(), in_id);
                }
            }

            Some(Ok(None))
        }

        (c, "<init>")
            if c.ends_with("BufferedOutputStream")
                || c.ends_with("FilterOutputStream")
                || c.ends_with("DataOutputStream") =>
        {
            let this_id = ctx.this();
            if ctx.args.len() > 1 {
                let out_id = ctx.arg(1);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("out".to_string(), out_id);
                }
            }

            Some(Ok(None))
        }

        ("java/io/DataOutputStream", "write") => {
            let this_id = ctx.this();
            if ctx.args.len() >= 4 {
                let arr_id = ctx.arg(1);
                let off = ctx.arg(2) as usize;
                let len = ctx.arg(3) as usize;
                let total = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };

                let (off, len) = match check_stream_range(off as u32, len as u32, total) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };

                let bytes: Vec<u8> = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        b[off..off + len].iter().map(|&x| x as u8).collect()
                    }
                    _ => Vec::new(),
                };

                if let Err(e) = dos_write(ctx, &bytes) { return Some(Err(e)); }
            } else if ctx.args.len() == 3 {
                let arr_id = ctx.arg(1);
                let bytes: Vec<u8> = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.iter().map(|&x| x as u8).collect(),
                    _ => Vec::new(),
                };

                if let Err(e) = dos_write(ctx, &bytes) { return Some(Err(e)); }
            } else {
                if let Err(e) = dos_write(ctx, &[ctx.arg(1) as u8]) { return Some(Err(e)); }
            }

            let _ = this_id;
            Some(Ok(None))
        }

        ("java/io/DataOutputStream", "writeInt") => {
            if let Err(e) = dos_write(ctx, &(ctx.arg(1) as i32).to_be_bytes()) { return Some(Err(e)); }
            Some(Ok(None))
        }

        ("java/io/DataOutputStream", "writeLong") => {
            if let Err(e) = dos_write(ctx, &(ctx.arg_u64(1) as i64).to_be_bytes()) { return Some(Err(e)); }
            Some(Ok(None))
        }

        ("java/io/DataOutputStream", "writeDouble") => {
            if let Err(e) = dos_write(ctx, &f64::from_bits(ctx.arg_u64(1)).to_be_bytes()) { return Some(Err(e)); }
            Some(Ok(None))
        }

        ("java/io/DataOutputStream", "writeFloat") => {
            if let Err(e) = dos_write(ctx, &f32::from_bits(ctx.arg(1)).to_be_bytes()) { return Some(Err(e)); }
            Some(Ok(None))
        }

        ("java/io/DataOutputStream", "writeBoolean") => {
            if let Err(e) = dos_write(ctx, &[if ctx.arg(1) != 0 { 1 } else { 0 }]) { return Some(Err(e)); }
            Some(Ok(None))
        }

        ("java/io/DataOutputStream", "writeByte") => {
            if let Err(e) = dos_write(ctx, &[ctx.arg(1) as u8]) { return Some(Err(e)); }
            Some(Ok(None))
        }

        ("java/io/DataOutputStream", "writeShort") => {
            if let Err(e) = dos_write(ctx, &(ctx.arg(1) as i16).to_be_bytes()) { return Some(Err(e)); }
            Some(Ok(None))
        }

        ("java/io/DataOutputStream", "writeChar") => {
            if let Err(e) = dos_write(ctx, &(ctx.arg(1) as u16).to_be_bytes()) { return Some(Err(e)); }
            Some(Ok(None))
        }

        ("java/io/DataOutputStream", "writeBytes") => {
            let text = ctx.vm.heap.get_string(ctx.arg(1)).map(|s| s.to_string()).unwrap_or_default();
            let bytes: Vec<u8> = text.chars().map(|c| c as u8).collect();
            if let Err(e) = dos_write(ctx, &bytes) { return Some(Err(e)); }

            Some(Ok(None))
        }

        ("java/io/DataOutputStream", "writeChars") => {
            let text = ctx.vm.heap.get_string(ctx.arg(1)).map(|s| s.to_string()).unwrap_or_default();
            let mut bytes = Vec::with_capacity(text.len() * 2);

            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&unit.to_be_bytes());
            }

            if let Err(e) = dos_write(ctx, &bytes) { return Some(Err(e)); }
            Some(Ok(None))
        }

        ("java/io/DataOutputStream", "writeUTF") => {
            let text = ctx.vm.heap.get_string(ctx.arg(1)).map(|s| s.to_string()).unwrap_or_default();
            let encoded = encode_mutf8(&text);
            let mut bytes = Vec::with_capacity(encoded.len() + 2);

            bytes.extend_from_slice(&(encoded.len() as u16).to_be_bytes());
            bytes.extend_from_slice(&encoded);
            if let Err(e) = dos_write(ctx, &bytes) { return Some(Err(e)); }

            Some(Ok(None))
        }

        ("java/io/DataOutputStream", "size") => {
            let this_id = ctx.this();
            let size = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("size").copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(size as u64)))
        }

        (c, "write") if c.ends_with("OutputStream") => {
            let this_id = ctx.this();
            if c != "java/io/ByteArrayOutputStream" && stream_closed(ctx.vm, this_id) {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let is_baos = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => {
                    &**class_name == "Ljava/io/ByteArrayOutputStream;"
                }
                _ => false,
            };

            if is_baos || c == "java/io/ByteArrayOutputStream" {
                let buf_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    fields.get("buf").copied().unwrap_or(0)
                } else {
                    0
                };

                if buf_id != 0 {
                    if ctx.args.len() >= 4 {
                        let src_id = ctx.arg(1);
                        let off = ctx.arg(2) as usize;
                        let len = ctx.arg(3) as usize;
                        let total = match ctx.vm.heap.get(src_id) {
                            Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                            _ => return Some(Err("java.lang.NullPointerException".to_string())),
                        };

                        let (off, len) = match check_stream_range(off as u32, len as u32, total) {
                            Ok(v) => v,
                            Err(e) => return Some(Err(e)),
                        };

                        let src_bytes = if let Some(DalvikObject::Array {
                            data: ArrayData::Byte(b),
                            ..
                        }) = ctx.vm.heap.get(src_id)
                        {
                            b[off..off + len].to_vec()
                        } else {
                            Vec::new()
                        };

                        let mut count = None;
                        if let Some(DalvikObject::Array {
                            data: ArrayData::Byte(dst),
                            ..
                        }) = ctx.vm.heap.get_mut(buf_id)
                        {
                            dst.extend_from_slice(&src_bytes);
                            count = Some(dst.len() as u32);
                        }

                        if let Some(c) = count {
                            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                                fields.insert("count".to_string(), c);
                            }
                        }
                    } else if ctx.args.len() == 2 {
                        let arg1 = ctx.arg(1);
                        let mut count = None;

                        if let Some(DalvikObject::Array {
                            data: ArrayData::Byte(src),
                            ..
                        }) = ctx.vm.heap.get(arg1)
                        {
                            let src_bytes = src.clone();
                            if let Some(DalvikObject::Array {
                                data: ArrayData::Byte(dst),
                                ..
                            }) = ctx.vm.heap.get_mut(buf_id)
                            {
                                dst.extend_from_slice(&src_bytes);
                                count = Some(dst.len() as u32);
                            }
                        } else {
                            let b = arg1 as i8;
                            if let Some(DalvikObject::Array {
                                data: ArrayData::Byte(dst),
                                ..
                            }) = ctx.vm.heap.get_mut(buf_id)
                            {
                                dst.push(b);
                                count = Some(dst.len() as u32);
                            }
                        }

                        if let Some(c) = count {
                            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                                fields.insert("count".to_string(), c);
                            }
                        }
                    }
                }

                return Some(Ok(None));
            }

            let mut target_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(target_id) {
                if let Some(&handle) = fields.get("socket_handle") {
                    let args = ctx.args.to_vec();
                    return Some(crate::native::net::write_socket_stream(ctx.vm, handle, &args));
                }

                if !fields.contains_key("path") {
                    if let Some(&out_id) = fields.get("out") {
                        if out_id != 0 && out_id != target_id {
                            target_id = out_id;
                            continue;
                        }
                    }
                }

                break;
            }

            if stream_closed(ctx.vm, target_id) {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let path_str = get_file_path(ctx.vm, target_id).unwrap_or_default();
            if !path_str.is_empty() {
                use std::io::Write;
                let opened = std::fs::OpenOptions::new().create(true).append(true).open(&path_str);
                let mut file = match opened {
                    Ok(f) => f,
                    Err(e) => {
                        if c == "java/io/PrintStream" {
                            set_trouble(ctx.vm, this_id);
                            return Some(Ok(None));
                        }

                        return Some(Err(format!("java.io.IOException: {}: {}", path_str, e)));
                    }
                };
                {
                    let write_result = (|| -> Result<(), String> {
                    if ctx.args.len() >= 4 {
                        let arr_id = ctx.arg(1);
                        let off = ctx.arg(2) as usize;
                        let len = ctx.arg(3) as usize;

                        let total = match ctx.vm.heap.get(arr_id) {
                            Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                            _ => return Err("java.lang.NullPointerException".to_string()),
                        };

                        let (off, len) = check_stream_range(off as u32, len as u32, total)?;

                        if let Some(DalvikObject::Array {
                            data: ArrayData::Byte(bytes),
                            ..
                        }) = ctx.vm.heap.get(arr_id)
                        {
                            let slice: Vec<u8> =
                                bytes[off..off + len].iter().map(|&b| b as u8).collect();

                            file.write_all(&slice).map_err(|e| format!("java.io.IOException: {}", e))?;
                        }
                    } else if ctx.args.len() == 2 {
                        let arg1 = ctx.arg(1);
                        if let Some(DalvikObject::Array {
                            data: ArrayData::Byte(bytes),
                            ..
                        }) = ctx.vm.heap.get(arg1)
                        {
                            let slice: Vec<u8> = bytes.iter().map(|&b| b as u8).collect();
                            file.write_all(&slice).map_err(|e| format!("java.io.IOException: {}", e))?;
                        } else {
                            let b = arg1 as u8;
                            file.write_all(&[b]).map_err(|e| format!("java.io.IOException: {}", e))?;
                        }
                    }

                    Ok(())
                    })();
                    if let Err(e) = write_result {
                        if c == "java/io/PrintStream" {
                            set_trouble(ctx.vm, this_id);
                        } else {
                            return Some(Err(e));
                        }
                    }
                }
            }

            Some(Ok(None))
        }

        (c, "flush") if c.ends_with("OutputStream") || c.ends_with("Writer") => {
            use std::io::Write;
            let this_id = ctx.this();

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&handle) = fields.get("socket_handle") {
                    let _ = crate::native::net::flush_socket_stream(handle);
                }
            }

            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().flush();
            Some(Ok(None))
        }

        ("java/io/ByteArrayOutputStream", "<init>") => {
            let this_id = ctx.this();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(Vec::new()),
            });

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("buf".to_string(), arr_id);
                fields.insert("count".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/ByteArrayOutputStream", "toByteArray") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let count = fields.get("count").copied().unwrap_or(0) as usize;

                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) = ctx.vm.heap.get(buf_id)
                {
                    let actual_len = count.min(b.len());
                    let cloned = b[..actual_len].to_vec();
                    let new_id = ctx.vm.heap.alloc(DalvikObject::Array {
                        element_type: crate::vm::intern_class_name("B"),
                        data: ArrayData::Byte(cloned),
                    });

                    return Some(Ok(Some(new_id as u64)));
                }
            }

            let empty_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(Vec::new()),
            });

            Some(Ok(Some(empty_id as u64)))
        }

        ("java/io/ByteArrayOutputStream", "size") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let count = fields.get("count").copied().unwrap_or(0);
                return Some(Ok(Some(count as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/io/ByteArrayOutputStream", "reset") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) = ctx.vm.heap.get_mut(buf_id)
                {
                    b.clear();
                }
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("count".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/ByteArrayOutputStream", "toString") => {
            let this_id = ctx.this();
            let (buf_id, count) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (fields.get("buf").copied().unwrap_or(0), fields.get("count").copied().unwrap_or(0) as usize),
                _ => (0, 0),
            };

            let raw: Vec<u8> = match ctx.vm.heap.get(buf_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                    let total = count.min(b.len());
                    b[..total].iter().map(|&x| x as u8).collect()
                }
                _ => Vec::new(),
            };

            let charset_name = if ctx.args.len() > 1 {
                ctx.vm.heap.get_string(ctx.arg(1)).map(|s| canonical_encoding(s)).unwrap_or_else(|| "UTF8".to_string())
            } else {
                "UTF8".to_string()
            };

            let text = decode_bytes(&raw, &charset_name);
            let id = ctx.vm.heap.alloc_string(&text);
            Some(Ok(Some(id as u64)))
        }

        ("java/io/ByteArrayOutputStream", "writeTo") => {
            let this_id = ctx.this();
            let out_id = ctx.arg(1);
            let (buf_id, count) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (fields.get("buf").copied().unwrap_or(0), fields.get("count").copied().unwrap_or(0) as usize),
                _ => (0, 0),
            };

            let raw: Vec<u8> = match ctx.vm.heap.get(buf_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                    let total = count.min(b.len());
                    b[..total].iter().map(|&x| x as u8).collect()
                }
                _ => Vec::new(),
            };

            if let Err(e) = write_stream_bytes(ctx.vm, out_id, &raw) { return Some(Err(e)); }
            Some(Ok(None))
        }

        ("java/io/BufferedReader", "<init>") => {
            let this_id = ctx.this();
            let in_id = ctx.arg(1);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("in".to_string(), in_id);
                fields.insert("pos".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/BufferedReader", "readLine") => {
            let this_id = ctx.this();
            let in_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("in").copied().unwrap_or(0)
            } else {
                0
            };

            let mut curr_in = in_id;
            while let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(curr_in) {
                if fields.contains_key("str") || fields.contains_key("buf") {
                    break;
                }

                if let Some(&next_in) = fields.get("in") {
                    if next_in != 0 && next_in != curr_in {
                        curr_in = next_in;
                        continue;
                    }
                }

                break;
            }

            let text = if curr_in != 0 {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(curr_in) {
                    if let Some(&str_id) = fields.get("str") {
                        ctx.vm.heap.get_string(str_id).map(|s| s.to_string())
                    } else if let Some(&buf_id) = fields.get("buf") {
                        if let Some(DalvikObject::Array {
                            data: ArrayData::Byte(bytes),
                            ..
                        }) = ctx.vm.heap.get(buf_id)
                        {
                            let count = fields.get("count").copied().unwrap_or(bytes.len() as u32) as usize;
                            let total = count.min(bytes.len());
                            let u8_bytes: Vec<u8> = bytes[..total].iter().map(|&b| b as u8).collect();

                            Some(String::from_utf8_lossy(&u8_bytes).to_string())
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };

            if let Some(full_text) = text {
                let pos = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    fields.get("pos").copied().unwrap_or(0) as usize
                } else {
                    0
                };

                if pos >= full_text.len() {
                    return Some(Ok(Some(0)));
                }

                let rem = &full_text[pos..];
                let line_len = rem.find('\n').unwrap_or(rem.len());
                let line = rem[..line_len].trim_end_matches('\r').to_string();
                let next_pos = (pos + line_len + 1).min(full_text.len());

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("pos".to_string(), next_pos as u32);
                }

                let line_id = ctx.vm.heap.alloc_string(&line);
                return Some(Ok(Some(line_id as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/io/DataInputStream", "readFully") => {
            let this_id = ctx.this();
            let dst_id = ctx.arg(1);
            let (off, len) = if ctx.args.len() >= 4 {
                (ctx.arg(2) as usize, ctx.arg(3) as usize)
            } else {
                let dst_len = if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) = ctx.vm.heap.get(dst_id)
                {
                    b.len()
                } else {
                    0
                };

                (0, dst_len)
            };

            let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;

                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(src),
                    ..
                }) = ctx.vm.heap.get(buf_id)
                {
                    let total = count.min(src.len());
                    if pos + len <= total {
                        let src_slice = src[pos..pos + len].to_vec();
                        if let Some(DalvikObject::Array {
                            data: ArrayData::Byte(dst),
                            ..
                        }) = ctx.vm.heap.get_mut(dst_id)
                        {
                            let end = (off + len).min(dst.len());
                            let actual = end.saturating_sub(off);

                            dst[off..off + actual].copy_from_slice(&src_slice[..actual]);
                        }

                        if let Some(DalvikObject::Instance { fields: f2, .. }) =
                            ctx.vm.heap.get_mut(stream_id)
                        {
                            f2.insert("pos".to_string(), (pos + len) as u32);
                        }

                        return Some(Ok(None));
                    }
                }
            }

            Some(Err("java.io.EOFException".to_string()))
        }

        ("java/io/DataInputStream", "readInt") => {
            let this_id = ctx.this();
            let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;

                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(src),
                    ..
                }) = ctx.vm.heap.get(buf_id)
                {
                    let total = count.min(src.len());
                    if pos + 4 <= total {
                        let b0 = src[pos] as u8 as u32;
                        let b1 = src[pos + 1] as u8 as u32;
                        let b2 = src[pos + 2] as u8 as u32;
                        let b3 = src[pos + 3] as u8 as u32;
                        let val = (b0 << 24) | (b1 << 16) | (b2 << 8) | b3;

                        if let Some(DalvikObject::Instance { fields: f2, .. }) =
                            ctx.vm.heap.get_mut(stream_id)
                        {
                            f2.insert("pos".to_string(), (pos + 4) as u32);
                        }

                        return Some(Ok(Some(val as u64)));
                    }
                }
            }

            Some(Err("java.io.EOFException".to_string()))
        }

        ("java/io/DataInputStream", "readShort") => {
            let this_id = ctx.this();
            let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;

                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(src),
                    ..
                }) = ctx.vm.heap.get(buf_id)
                {
                    let total = count.min(src.len());
                    if pos + 2 <= total {
                        let b0 = src[pos] as u8 as i16;
                        let b1 = src[pos + 1] as u8 as i16;
                        let val = ((b0 << 8) | b1) as i32 as u32;

                        if let Some(DalvikObject::Instance { fields: f2, .. }) =
                            ctx.vm.heap.get_mut(stream_id)
                        {
                            f2.insert("pos".to_string(), (pos + 2) as u32);
                        }

                        return Some(Ok(Some(val as u64)));
                    }
                }
            }

            Some(Err("java.io.EOFException".to_string()))
        }

        ("java/io/DataInputStream", "readByte") => {
            let this_id = ctx.this();
            let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;

                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(src),
                    ..
                }) = ctx.vm.heap.get(buf_id)
                {
                    let total = count.min(src.len());
                    if pos < total {
                        let b = src[pos] as i32 as u32;
                        if let Some(DalvikObject::Instance { fields: f2, .. }) =
                            ctx.vm.heap.get_mut(stream_id)
                        {
                            f2.insert("pos".to_string(), (pos + 1) as u32);
                        }

                        return Some(Ok(Some(b as u64)));
                    }
                }
            }

            Some(Err("java.io.EOFException".to_string()))
        }

        ("java/io/DataInputStream", "readUnsignedByte") => {
            let this_id = ctx.this();
            let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;

                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(src),
                    ..
                }) = ctx.vm.heap.get(buf_id)
                {
                    let total = count.min(src.len());
                    if pos < total {
                        let b = (src[pos] as u8) as u64;
                        if let Some(DalvikObject::Instance { fields: f2, .. }) =
                            ctx.vm.heap.get_mut(stream_id)
                        {
                            f2.insert("pos".to_string(), (pos + 1) as u32);
                        }

                        return Some(Ok(Some(b)));
                    }
                }
            }

            Some(Err("java.io.EOFException".to_string()))
        }

        ("java/io/DataInputStream", "readUnsignedShort") => {
            let this_id = ctx.this();
            let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
                let buf_id = fields.get("buf").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                let count = fields.get("count").copied().unwrap_or(0) as usize;

                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(src),
                    ..
                }) = ctx.vm.heap.get(buf_id)
                {
                    let total = count.min(src.len());
                    if pos + 2 <= total {
                        let b0 = src[pos] as u8 as u32;
                        let b1 = src[pos + 1] as u8 as u32;
                        let val = (b0 << 8) | b1;

                        if let Some(DalvikObject::Instance { fields: f2, .. }) =
                            ctx.vm.heap.get_mut(stream_id)
                        {
                            f2.insert("pos".to_string(), (pos + 2) as u32);
                        }

                        return Some(Ok(Some(val as u64)));
                    }
                }
            }

            Some(Err("java.io.EOFException".to_string()))
        }

        ("java/io/DataInputStream", "readLong") => {
            match dis_read_bytes(ctx, 8) {
                Ok(b) => Some(Ok(Some(i64::from_be_bytes(b.try_into().unwrap()) as u64))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/io/DataInputStream", "readDouble") => {
            match dis_read_bytes(ctx, 8) {
                Ok(b) => Some(Ok(Some(f64::from_be_bytes(b.try_into().unwrap()).to_bits()))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/io/DataInputStream", "readFloat") => {
            match dis_read_bytes(ctx, 4) {
                Ok(b) => Some(Ok(Some(f32::from_be_bytes(b.try_into().unwrap()).to_bits() as u64))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/io/DataInputStream", "readBoolean") => {
            match dis_read_bytes(ctx, 1) {
                Ok(b) => Some(Ok(Some(if b[0] != 0 { 1 } else { 0 }))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/io/DataInputStream", "readChar") => {
            match dis_read_bytes(ctx, 2) {
                Ok(b) => Some(Ok(Some(u16::from_be_bytes(b.try_into().unwrap()) as u64))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/io/DataInputStream", "readUTF") => {
            let len_bytes = match dis_read_bytes(ctx, 2) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };

            let len = u16::from_be_bytes(len_bytes.try_into().unwrap()) as usize;
            match dis_read_bytes(ctx, len) {
                Ok(b) => {
                    let text = decode_mutf8(&b);
                    let id = ctx.vm.heap.alloc_string(&text);

                    Some(Ok(Some(id as u64)))
                }
                Err(e) => Some(Err(e)),
            }
        }
        ("java/io/Reader", "<init>") | ("java/io/Writer", "<init>") => Some(Ok(None)),
        ("java/io/InputStreamReader", "<init>") => {
            let this_id = ctx.this();
            let in_id = ctx.arg(1);

            if in_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let charset_name = if ctx.args.len() > 2 {
                ctx.vm.heap.get_string(ctx.arg(2)).map(|s| canonical_encoding(s)).unwrap_or_else(|| "UTF8".to_string())
            } else {
                "UTF8".to_string()
            };

            let charset_id = ctx.vm.heap.alloc_string(&charset_name);
            let units_id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("C"), data: ArrayData::Char(Vec::new()) });

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("in".to_string(), in_id);
                fields.insert("charset".to_string(), charset_id);
                fields.insert("units".to_string(), units_id);
                fields.insert("dpos".to_string(), 0);
                fields.insert("eof".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/FileReader", "<init>") => {
            let this_id = ctx.this();
            let path_str = if ctx.args.len() > 1 {
                let arg = ctx.arg(1);

                ctx.vm.heap.get_string(arg).map(|s| s.to_string()).or_else(|| get_file_path(ctx.vm, arg)).unwrap_or_default()
            } else {
                String::new()
            };

            match std::fs::read(&path_str) {
                Ok(bytes) => {
                    let arr_id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("B"), data: ArrayData::Byte(bytes.iter().map(|&b| b as i8).collect()) });
                    let charset_id = ctx.vm.heap.alloc_string("UTF8");
                    let units_id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("C"), data: ArrayData::Char(Vec::new()) });

                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert("buf".to_string(), arr_id);
                        fields.insert("pos".to_string(), 0);
                        fields.insert("count".to_string(), bytes.len() as u32);
                        fields.insert("charset".to_string(), charset_id);
                        fields.insert("units".to_string(), units_id);
                        fields.insert("dpos".to_string(), 0);
                        fields.insert("eof".to_string(), 0);
                    }

                    Some(Ok(None))
                }
                Err(_) => Some(Err(format!("java.io.FileNotFoundException: {}", path_str))),
            }
        }

        ("java/io/InputStreamReader", "read") => {
            let this_id = ctx.this();
            let (units_id, dpos, units_len) = isr_fill(ctx, this_id);

            if ctx.args.len() == 1 {
                if dpos < units_len {
                    let unit = match ctx.vm.heap.get(units_id) {
                        Some(DalvikObject::Array { data: ArrayData::Char(u), .. }) => u[dpos] as u64,
                        _ => 0,
                    };

                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert("dpos".to_string(), (dpos + 1) as u32);
                    }

                    return Some(Ok(Some(unit)));
                }

                return Some(Ok(Some(0xffffffff)));
            }

            let dst_id = ctx.arg(1);
            let (off, len) = if ctx.args.len() >= 4 {
                (ctx.arg(2) as usize, ctx.arg(3) as usize)
            } else {
                let dst_len = match ctx.vm.heap.get(dst_id) {
                    Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c.len(),
                    _ => 0,
                };

                (0, dst_len)
            };

            if len == 0 {
                return Some(Ok(Some(0)));
            }

            let avail = units_len.saturating_sub(dpos);
            let n = len.min(avail);

            if n == 0 {
                return Some(Ok(Some(0xffffffff)));
            }

            let slice: Vec<u16> = match ctx.vm.heap.get(units_id) {
                Some(DalvikObject::Array { data: ArrayData::Char(u), .. }) => u[dpos..dpos + n].to_vec(),
                _ => Vec::new(),
            };

            if let Some(DalvikObject::Array { data: ArrayData::Char(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                let end = (off + n).min(dst.len());
                let actual = end.saturating_sub(off);
                dst[off..off + actual].copy_from_slice(&slice[..actual]);

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("dpos".to_string(), (dpos + actual) as u32);
                }

                return Some(Ok(Some(actual as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/io/InputStreamReader", "getEncoding") => {
            let this_id = ctx.this();
            let cs = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("charset").copied().unwrap_or(0),
                _ => 0,
            };

            if cs != 0 {
                return Some(Ok(Some(cs as u64)));
            }

            let id = ctx.vm.heap.alloc_string("UTF8");
            Some(Ok(Some(id as u64)))
        }

        ("java/io/OutputStreamWriter", "<init>") => {
            let this_id = ctx.this();
            let out_id = ctx.arg(1);

            if out_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let charset_name = if ctx.args.len() > 2 {
                ctx.vm.heap.get_string(ctx.arg(2)).map(|s| canonical_encoding(s)).unwrap_or_else(|| "UTF8".to_string())
            } else {
                "UTF8".to_string()
            };

            let charset_id = ctx.vm.heap.alloc_string(&charset_name);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("out".to_string(), out_id);
                fields.insert("charset".to_string(), charset_id);
            }

            Some(Ok(None))
        }

        ("java/io/FileWriter", "<init>") => {
            let this_id = ctx.this();
            let path_str = if ctx.args.len() > 1 {
                let arg = ctx.arg(1);

                ctx.vm.heap.get_string(arg).map(|s| s.to_string()).or_else(|| get_file_path(ctx.vm, arg)).unwrap_or_default()
            } else {
                String::new()
            };

            let append = ctx.args.len() > 2 && ctx.arg(2) != 0;
            if path_str.is_empty() {
                return Some(Err("java.io.FileNotFoundException: (No such file or directory)".to_string()));
            }

            if let Some(parent) = std::path::Path::new(&path_str).parent() {
                if !parent.as_os_str().is_empty() {
                    if let Err(e) = std::fs::create_dir_all(parent) {
                        return Some(Err(format!("java.io.IOException: {}: {}", path_str, e)));
                    }
                }
            }

            let opened = if append {
                std::fs::OpenOptions::new().create(true).append(true).open(&path_str)
            } else {
                std::fs::File::create(&path_str)
            };
            if let Err(e) = opened {
                return Some(Err(format!("java.io.FileNotFoundException: {} ({})", path_str, e)));
            }

            let path_id = ctx.vm.heap.alloc_string(&path_str);

            let charset_id = ctx.vm.heap.alloc_string("UTF8");
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("path".to_string(), path_id);
                fields.insert("charset".to_string(), charset_id);
            }

            Some(Ok(None))
        }

        (c, "write") if c == "java/io/OutputStreamWriter" || c == "java/io/FileWriter" => {
            let this_id = ctx.this();
            let (out_id, charset_name) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let cs = fields.get("charset").copied().unwrap_or(0);

                    (fields.get("out").copied().unwrap_or(this_id), if cs != 0 { ctx.vm.heap.get_string(cs).map(|s| s.to_string()).unwrap_or_default() } else { "UTF8".to_string() })
                }
                _ => (this_id, "UTF8".to_string()),
            };

            let text = match ctx.sig {
                Some("(I)V") => char::from_u32(ctx.arg(1)).map(|c| c.to_string()).unwrap_or_default(),
                Some("([CII)V") => {
                    let arr_id = ctx.arg(1);
                    let off = ctx.arg(2) as usize;
                    let len = ctx.arg(3) as usize;

                    match ctx.vm.heap.get(arr_id) {
                        Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
                            let end = (off + len).min(chars.len());
                            String::from_utf16_lossy(&chars[off..end])
                        }
                        _ => String::new(),
                    }
                }

                Some("(Ljava/lang/String;II)V") => {
                    let s = ctx.vm.heap.get_string(ctx.arg(1)).map(|s| s.to_string()).unwrap_or_default();
                    let units: Vec<u16> = s.encode_utf16().collect();
                    let off = ctx.arg(2) as usize;
                    let len = ctx.arg(3) as usize;
                    let end = (off + len).min(units.len());

                    if off < units.len() { String::from_utf16_lossy(&units[off..end]) } else { String::new() }
                }
                Some("(Ljava/lang/String;)V") => ctx.vm.heap.get_string(ctx.arg(1)).map(|s| s.to_string()).unwrap_or_default(),
                _ => String::new(),
            };

            let bytes = encode_text(&text, &charset_name);
            if let Err(e) = write_stream_bytes(ctx.vm, out_id, &bytes) { return Some(Err(e)); }
            Some(Ok(None))
        }

        ("java/io/OutputStreamWriter", "getEncoding") => {
            let this_id = ctx.this();
            let cs = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("charset").copied().unwrap_or(0),
                _ => 0,
            };

            if cs != 0 {
                return Some(Ok(Some(cs as u64)));
            }

            let id = ctx.vm.heap.alloc_string("UTF8");
            Some(Ok(Some(id as u64)))
        }

        ("java/io/PrintWriter", "<init>") => {
            let this_id = ctx.this();
            let out_id = ctx.arg(1);
            let is_err = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(out_id) {
                fields.get("is_err").copied().unwrap_or(0)
            } else {
                0
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("out".to_string(), out_id);
                fields.insert("is_err".to_string(), is_err);
            }

            Some(Ok(None))
        }

        ("java/io/PrintWriter", "write") => {
            let this_id = ctx.this();
            let is_err = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("is_err").copied().unwrap_or(0) == 1
            } else {
                false
            };

            let text = if ctx.args.len() > 1 {
                let arg_id = ctx.arg(1);
                if let Some(s) = ctx.vm.heap.get_string(arg_id) {
                    s.to_string()
                } else if let Some(DalvikObject::Array {
                    data: ArrayData::Char(chars),
                    ..
                }) = ctx.vm.heap.get(arg_id)
                {
                    let off = ctx.args.get(2).copied().unwrap_or(0) as usize;
                    let len = ctx.args.get(3).copied().unwrap_or(chars.len() as u32) as usize;
                    let end = (off + len).min(chars.len());

                    chars[off..end]
                        .iter()
                        .filter_map(|&c| char::from_u32(c as u32))
                        .collect()
                } else if ctx.shorty == "VI" {
                    char::from_u32(arg_id).unwrap_or('?').to_string()
                } else {
                    format_arg(ctx.vm, ctx.shorty, ctx.rest_args(1))
                }
            } else {
                "".to_string()
            };

            let has_out = matches!(ctx.vm.heap.get(this_id), Some(DalvikObject::Instance { fields, .. }) if fields.contains_key("out"));
            if has_out {
                if deliver_text(ctx.vm, this_id, &text).is_err() { set_trouble(ctx.vm, this_id); }
                return Some(Ok(None));
            }

            if let Some(buf) = &mut ctx.vm.stdout_buffer {
                buf.push_str(&text);
            } else if is_err {
                use std::io::Write;
                eprint!("{}", text);
                let _ = std::io::stderr().flush();
            } else {
                use std::io::Write;
                print!("{}", text);
                let _ = std::io::stdout().flush();
            }

            Some(Ok(None))
        }

        ("java/io/PrintWriter", "format") | ("java/io/PrintWriter", "printf") => {
            let this_id = ctx.this();
            if ctx.args.len() > 1 {
                let fmt_id = ctx.arg(1);
                if let Some(fmt) = ctx.vm.heap.get_string(fmt_id) {
                    if let Some(buf) = &mut ctx.vm.stdout_buffer {
                        buf.push_str(fmt);
                    } else {
                        print!("{}", fmt);
                    }
                }
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/io/PrintWriter", "flush")
        | ("java/io/PrintWriter", "close")
        | ("java/io/PrintStream", "flush")
        | ("java/io/PrintStream", "close") => {
            use std::io::Write;
            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().flush();

            Some(Ok(None))
        }
        ("java/io/PrintWriter", "checkError") | ("java/io/PrintStream", "checkError") => {
            let this_id = ctx.this();
            let trouble = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("trouble").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_bool(trouble != 0))
        }
        ("java/io/StringWriter", "<init>") => {
            let this_id = ctx.this();
            let s_id = ctx.vm.heap.alloc_string("");

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("buf".to_string(), s_id);
            }

            Some(Ok(None))
        }

        ("java/io/StringWriter", "write") => {
            let this_id = ctx.this();
            let text = match ctx.sig {
                Some("(I)V") => char::from_u32(ctx.arg(1)).map(|c| c.to_string()).unwrap_or_default(),
                Some("([CII)V") => {
                    let arr_id = ctx.arg(1);
                    let off = ctx.arg(2) as usize;
                    let len = ctx.arg(3) as usize;

                    match ctx.vm.heap.get(arr_id) {
                        Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
                            let end = (off + len).min(chars.len());
                            if off < chars.len() { String::from_utf16_lossy(&chars[off..end]) } else { String::new() }
                        }
                        _ => String::new(),
                    }
                }

                Some("(Ljava/lang/String;II)V") => {
                    let s = ctx.vm.heap.get_string(ctx.arg(1)).map(|s| s.to_string()).unwrap_or_default();
                    let units: Vec<u16> = s.encode_utf16().collect();
                    let off = ctx.arg(2) as usize;
                    let len = ctx.arg(3) as usize;
                    let end = (off + len).min(units.len());

                    if off < units.len() { String::from_utf16_lossy(&units[off..end]) } else { String::new() }
                }

                _ => {
                    if let Some(s) = ctx.vm.heap.get_string(ctx.arg(1)) {
                        s.to_string()
                    } else {
                        format_arg(ctx.vm, ctx.shorty, ctx.rest_args(1))
                    }
                }
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&buf_id) = fields.get("buf") {
                    let mut prev = ctx.vm.heap.get_string(buf_id).unwrap_or("").to_string();
                    prev.push_str(&text);
                    let new_id = ctx.vm.heap.alloc_string(&prev);

                    if let Some(DalvikObject::Instance { fields: f2, .. }) =
                        ctx.vm.heap.get_mut(this_id)
                    {
                        f2.insert("buf".to_string(), new_id);
                    }
                }
            }

            Some(Ok(None))
        }

        ("java/io/StringWriter", "append") => {
            let this_id = ctx.this();
            let text = match ctx.sig {
                Some("(C)Ljava/io/StringWriter;") => char::from_u32(ctx.arg(1)).map(|c| c.to_string()).unwrap_or_default(),
                Some("(Ljava/lang/CharSequence;II)Ljava/io/StringWriter;") => {
                    let full = char_sequence_text(ctx.vm, ctx.arg(1));
                    let units: Vec<u16> = full.encode_utf16().collect();
                    let start = ctx.arg(2) as usize;
                    let end = (ctx.arg(3) as usize).min(units.len());

                    if start < units.len() { String::from_utf16_lossy(&units[start..end]) } else { String::new() }
                }
                _ => char_sequence_text(ctx.vm, ctx.arg(1)),
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&buf_id) = fields.get("buf") {
                    let mut prev = ctx.vm.heap.get_string(buf_id).unwrap_or("").to_string();
                    prev.push_str(&text);
                    let new_id = ctx.vm.heap.alloc_string(&prev);

                    if let Some(DalvikObject::Instance { fields: f2, .. }) = ctx.vm.heap.get_mut(this_id) {
                        f2.insert("buf".to_string(), new_id);
                    }
                }
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/io/Writer", "write") => {
            let this_id = ctx.this();
            match ctx.sig {
                Some("(Ljava/lang/String;)V") => {
                    let text = ctx.vm.heap.get_string(ctx.arg(1)).map(|s| s.to_string()).unwrap_or_default();
                    if let Err(e) = deliver_text(ctx.vm, this_id, &text) { return Some(Err(e)); }
                    Some(Ok(None))
                }

                Some("(I)V") => {
                    let text = char::from_u32(ctx.arg(1)).map(|c| c.to_string()).unwrap_or_default();
                    if let Err(e) = deliver_text(ctx.vm, this_id, &text) { return Some(Err(e)); }
                    Some(Ok(None))
                }
                _ => None,
            }
        }

        ("java/io/Writer", "append") => {
            let this_id = ctx.this();
            let text = match ctx.sig {
                Some("(C)Ljava/io/Writer;") | Some("(C)Ljava/lang/Appendable;") => char::from_u32(ctx.arg(1)).map(|c| c.to_string()).unwrap_or_default(),
                Some("(Ljava/lang/CharSequence;II)Ljava/io/Writer;") | Some("(Ljava/lang/CharSequence;II)Ljava/lang/Appendable;") => {
                    let full = char_sequence_text(ctx.vm, ctx.arg(1));
                    let units: Vec<u16> = full.encode_utf16().collect();
                    let start = ctx.arg(2) as usize;
                    let end = (ctx.arg(3) as usize).min(units.len());

                    if start < units.len() { String::from_utf16_lossy(&units[start..end]) } else { String::new() }
                }
                _ => char_sequence_text(ctx.vm, ctx.arg(1)),
            };

            if let Err(e) = deliver_text(ctx.vm, this_id, &text) { return Some(Err(e)); }
            Some(Ok(Some(this_id as u64)))
        }

        ("java/io/StringWriter", "toString") => {
            let this_id = ctx.this();
            let mut res_id = 0;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&buf_id) = fields.get("buf") {
                    res_id = buf_id;
                }
            }

            if res_id == 0 {
                res_id = ctx.vm.heap.alloc_string("");
            }

            Some(Ok(Some(res_id as u64)))
        }

        ("java/io/StringWriter", "getBuffer") => {
            let this_id = ctx.this();
            Some(Ok(Some(this_id as u64)))
        }
        ("java/io/StringWriter", "flush") | ("java/io/StringWriter", "close") => Some(Ok(None)),
        ("java/io/BufferedWriter", "<init>") => {
            let this_id = ctx.this();
            let out_id = ctx.arg(1);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("out".to_string(), out_id);
            }

            Some(Ok(None))
        }

        ("java/io/BufferedWriter", "write") => {
            let this_id = ctx.this();
            let out_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("out").copied().unwrap_or(0),
                _ => 0,
            };

            let text = match ctx.sig {
                Some("(I)V") => char::from_u32(ctx.arg(1)).map(|c| c.to_string()).unwrap_or_default(),
                Some("([CII)V") => {
                    let arr_id = ctx.arg(1);
                    let off = ctx.arg(2) as usize;
                    let len = ctx.arg(3) as usize;

                    match ctx.vm.heap.get(arr_id) {
                        Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
                            let end = (off + len).min(chars.len());
                            if off < chars.len() { String::from_utf16_lossy(&chars[off..end]) } else { String::new() }
                        }
                        _ => String::new(),
                    }
                }

                Some("(Ljava/lang/String;II)V") => {
                    let s = ctx.vm.heap.get_string(ctx.arg(1)).map(|s| s.to_string()).unwrap_or_default();
                    let units: Vec<u16> = s.encode_utf16().collect();
                    let off = ctx.arg(2) as usize;
                    let len = ctx.arg(3) as usize;
                    let end = (off + len).min(units.len());

                    if off < units.len() { String::from_utf16_lossy(&units[off..end]) } else { String::new() }
                }

                _ => {
                    if let Some(s) = ctx.vm.heap.get_string(ctx.arg(1)) {
                        s.to_string()
                    } else {
                        format_arg(ctx.vm, ctx.shorty, ctx.rest_args(1))
                    }
                }
            };

            if out_id != 0 {
                if let Err(e) = deliver_text(ctx.vm, out_id, &text) { return Some(Err(e)); }
            }

            Some(Ok(None))
        }

        ("java/io/BufferedWriter", "newLine") => {
            let this_id = ctx.this();
            let out_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("out").copied().unwrap_or(0),
                _ => 0,
            };

            if out_id != 0 {
                if let Err(e) = deliver_text(ctx.vm, out_id, "\n") { return Some(Err(e)); }
            }

            Some(Ok(None))
        }
        ("java/io/BufferedWriter", "flush") | ("java/io/BufferedWriter", "close") => Some(Ok(None)),
        ("java/io/StringReader", "<init>") => {
            let this_id = ctx.this();
            let str_id = ctx.arg(1);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("str".to_string(), str_id);
                fields.insert("pos".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/StringReader", "read") => {
            let this_id = ctx.this();
            let state = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let str_id = fields.get("str").copied().unwrap_or(0);
                let pos = fields.get("pos").copied().unwrap_or(0) as usize;

                ctx.vm.heap.get_string(str_id).map(|s| (s.encode_utf16().collect::<Vec<u16>>(), pos))
            } else {
                None
            };

            if let Some((units, pos)) = state {
                if ctx.args.len() == 1 {
                    if pos < units.len() {
                        let ch = units[pos] as u64;
                        if let Some(DalvikObject::Instance { fields: f2, .. }) =
                            ctx.vm.heap.get_mut(this_id)
                        {
                            f2.insert("pos".to_string(), (pos + 1) as u32);
                        }

                        return Some(Ok(Some(ch)));
                    }
                } else {
                    let dst_id = ctx.arg(1);
                    let off = ctx.args.get(2).copied().unwrap_or(0) as usize;
                    let len = if ctx.args.len() >= 4 {
                        ctx.arg(3) as usize
                    } else {
                        match ctx.vm.heap.get(dst_id) {
                            Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c.len(),
                            _ => 0,
                        }
                    };

                    if len == 0 {
                        return Some(Ok(Some(0)));
                    }

                    if pos >= units.len() {
                        return Some(Ok(Some(0xffffffff)));
                    }

                    let avail = units.len() - pos;
                    let to_read = len.min(avail);
                    let mut actual = 0;

                    if let Some(DalvikObject::Array {
                        data: ArrayData::Char(dst_chars),
                        ..
                    }) = ctx.vm.heap.get_mut(dst_id)
                    {
                        let end = (off + to_read).min(dst_chars.len());
                        actual = end.saturating_sub(off);
                        dst_chars[off..off + actual].copy_from_slice(&units[pos..pos + actual]);
                    }

                    if actual > 0 {
                        if let Some(DalvikObject::Instance { fields: f2, .. }) =
                            ctx.vm.heap.get_mut(this_id)
                        {
                            f2.insert("pos".to_string(), (pos + actual) as u32);
                        }

                        return Some(Ok(Some(actual as u64)));
                    }
                }
            }

            Some(Ok(Some(0xffffffff)))
        }

        ("java/io/StringReader", "skip") => {
            let this_id = ctx.this();
            let n = ctx.arg_u64(1) as i64;
            let mut skipped = 0u64;

            if n > 0 {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let str_id = fields.get("str").copied().unwrap_or(0);
                    let pos = fields.get("pos").copied().unwrap_or(0) as usize;
                    let total = ctx.vm.heap.get_string(str_id).map(|s| s.encode_utf16().count()).unwrap_or(0);

                    skipped = ((n as usize).min(total.saturating_sub(pos))) as u64;
                    let new_pos = (pos as u64 + skipped) as u32;

                    if let Some(DalvikObject::Instance { fields: f2, .. }) = ctx.vm.heap.get_mut(this_id) {
                        f2.insert("pos".to_string(), new_pos);
                    }
                }
            }

            Some(Ok(Some(skipped)))
        }
        ("java/io/StringReader", "ready") => Some(Ok(Some(1))),
        ("java/io/StringReader", "close") => Some(Ok(None)),
        ("java/io/Reader", "read") => {
            let this_id = ctx.this();
            let clean = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => class_name.trim_start_matches('L').trim_end_matches(';').to_string(),
                _ => String::new(),
            };

            let dst_id = ctx.arg(1);
            let dst_len = match ctx.vm.heap.get(dst_id) {
                Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c.len(),
                _ => 0,
            };

            if clean == "java/io/StringReader" {
                let state = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let str_id = fields.get("str").copied().unwrap_or(0);
                    let pos = fields.get("pos").copied().unwrap_or(0) as usize;

                    ctx.vm.heap.get_string(str_id).map(|s| (s.encode_utf16().collect::<Vec<u16>>(), pos))
                } else {
                    None
                };

                if let Some((units, pos)) = state {
                    if pos >= units.len() {
                        return Some(Ok(Some(0xffffffff)));
                    }

                    let to_read = dst_len.min(units.len() - pos);
                    if let Some(DalvikObject::Array { data: ArrayData::Char(dst_chars), .. }) = ctx.vm.heap.get_mut(dst_id) {
                        let actual = to_read.min(dst_chars.len());
                        dst_chars[..actual].copy_from_slice(&units[pos..pos + actual]);

                        if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                            fields.insert("pos".to_string(), (pos + actual) as u32);
                        }

                        return Some(Ok(Some(actual as u64)));
                    }
                }

                return Some(Ok(Some(0xffffffff)));
            }

            if clean == "java/io/InputStreamReader" || clean == "java/io/FileReader" {
                let (units_id, dpos, units_len) = isr_fill(ctx, this_id);
                let avail = units_len.saturating_sub(dpos);
                let n = dst_len.min(avail);

                if n == 0 {
                    return Some(Ok(Some(0xffffffff)));
                }

                let slice: Vec<u16> = match ctx.vm.heap.get(units_id) {
                    Some(DalvikObject::Array { data: ArrayData::Char(u), .. }) => u[dpos..dpos + n].to_vec(),
                    _ => Vec::new(),
                };

                if let Some(DalvikObject::Array { data: ArrayData::Char(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                    let actual = n.min(dst.len());
                    dst[..actual].copy_from_slice(&slice[..actual]);

                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert("dpos".to_string(), (dpos + actual) as u32);
                    }

                    return Some(Ok(Some(actual as u64)));
                }

                return Some(Ok(Some(0)));
            }

            None
        }
        _ => None,
    }
}
