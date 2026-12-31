use std::path::Path;

use crate::vm::{ArrayData, DalvikObject, NativeResource};
use super::common::{format_arg, get_file_path, to_i8_vec};
use super::call::NativeCall;

fn alloc_path(vm: &mut crate::vm::Vm, path_str: &str) -> u32 {
    let path_id = vm.heap.alloc_string(path_str);
    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_PATH.to_string(), path_id);
    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/nio/file/Path;"),
        fields: fields.into(),
    })
}

fn guest_host_path(path_str: &str) -> String {
    let stripped = path_str.strip_prefix(r"\\?\").unwrap_or(path_str);
    let bytes = stripped.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if cfg!(windows) || drive || stripped.starts_with("\\\\") {
        stripped.replace('\\', "/")
    } else {
        stripped.to_string()
    }
}

fn join_guest_path(parent: &str, name: &str) -> String {
    if parent.ends_with('/') {
        format!("{}{}", parent, name)
    } else {
        format!("{}/{}", parent, name)
    }
}

fn path_elements(path_str: &str) -> Vec<String> {
    if path_str.is_empty() {
        return vec![String::new()];
    }

    path_str.split('/').filter(|s| !s.is_empty()).map(|s| s.to_string()).collect()
}

fn iterable_elements(vm: &crate::vm::Vm, id: u32) -> Vec<u32> {
    let mut cur = id;
    for _ in 0..16 {
        match vm.heap.get(cur) {
            Some(DalvikObject::Instance { fields, .. }) => {
                if let Some(&inner) = fields.get(crate::vm::FIELD_VIEW_OF)
                    && inner != 0 && inner != cur {
                    cur = inner;
                    continue;
                }

                if fields.coll.is_some() {
                    return (0..fields.coll_len()).filter_map(|i| fields.elem_ref(i).copied()).collect();
                }

                for &fid in fields.values() {
                    if let Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) = vm.heap.get(fid) {
                        return ids.clone();
                    }
                }

                return Vec::new();
            }
            Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) => return ids.clone(),
            _ => return Vec::new(),
        }
    }

    Vec::new()
}

fn element_text(vm: &crate::vm::Vm, id: u32) -> String {
    if id == 0 {
        return "null".to_string();
    }

    if let Some(s) = vm.heap.get_string(id) {
        return s.to_string();
    }

    if let Some(DalvikObject::Instance { class_name, fields }) = vm.heap.get(id)
        && (class_name.contains("StringBuilder") || class_name.contains("StringBuffer"))
        && let Some(&vid) = fields.get(crate::vm::FIELD_VALUE)
        && let Some(s) = vm.heap.get_string(vid) {
        return s.to_string();
    }

    format_arg(vm, "LL", &[id])
}

pub(crate) fn charset_name_of(vm: &crate::vm::Vm, id: u32) -> String {
    if let Some(s) = vm.heap.get_string(id) {
        return s.to_string();
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(id)
        && let Some(&name_id) = fields.get(crate::vm::FIELD_NAME)
        && let Some(s) = vm.heap.get_string(name_id) {
        return s.to_string();
    }

    String::new()
}

fn npe() -> String {
    "java.lang.NullPointerException".to_string()
}

fn ioobe() -> String {
    "java.lang.IndexOutOfBoundsException".to_string()
}

fn readonly_err() -> String {
    "java.nio.ReadOnlyBufferException".to_string()
}

fn legal_charset_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+' | ':'))
}

pub(crate) fn canonical_charset(name: &str) -> Option<&'static str> {
    match name.to_ascii_uppercase().replace('_', "-").as_str() {
        "UTF-8" | "UTF8" => Some("UTF-8"),
        "ISO-8859-1" | "ISO8859-1" | "ISO88591" | "LATIN1" | "ISO-8859" => Some("ISO-8859-1"),
        "US-ASCII" | "USASCII" | "ASCII" | "ISO646-US" | "ANSI-X3.4-1968" => Some("US-ASCII"),
        "UTF-16BE" | "UTF16BE" => Some("UTF-16BE"),
        "UTF-16LE" | "UTF16LE" => Some("UTF-16LE"),
        "UTF-16" | "UTF16" => Some("UTF-16"),
        "UTF-32BE" | "UTF32BE" => Some("UTF-32BE"),
        "UTF-32LE" | "UTF32LE" => Some("UTF-32LE"),
        "UTF-32" | "UTF32" => Some("UTF-32"),
        _ => None,
    }
}

fn decode_utf16_units(bytes: &[u8], little_endian: bool) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        units.push(if little_endian { u16::from_le_bytes([pair[0], pair[1]]) } else { u16::from_be_bytes([pair[0], pair[1]]) });
    }

    let mut text: String = char::decode_utf16(units).map(|r| r.unwrap_or('\u{fffd}')).collect();
    if bytes.len() % 2 == 1 {
        text.push('\u{fffd}');
    }

    text
}

pub(crate) fn decode_bytes(bytes: &[u8], charset_name: &str) -> Result<String, String> {
    let charset = match canonical_charset(charset_name) {
        Some(c) => c,
        None => return Err(format!("java.nio.charset.UnsupportedCharsetException: {}", charset_name)),
    };

    let text = match charset {
        "UTF-8" => String::from_utf8_lossy(bytes).into_owned(),
        "ISO-8859-1" => bytes.iter().map(|&b| b as char).collect(),
        "US-ASCII" => bytes.iter().map(|&b| if b < 0x80 { b as char } else { '\u{fffd}' }).collect(),
        "UTF-16BE" => decode_utf16_units(bytes, false),
        "UTF-16LE" => decode_utf16_units(bytes, true),
        "UTF-16" => {
            if bytes.starts_with(&[0xfe, 0xff]) {
                decode_utf16_units(&bytes[2..], false)
            } else if bytes.starts_with(&[0xff, 0xfe]) {
                decode_utf16_units(&bytes[2..], true)
            } else {
                decode_utf16_units(bytes, false)
            }
        }
        "UTF-32BE" | "UTF-32LE" | "UTF-32" => {
            let (body, little_endian) = if charset == "UTF-32" && bytes.starts_with(&[0, 0, 0xfe, 0xff]) {
                (&bytes[4..], false)
            } else if charset == "UTF-32" && bytes.starts_with(&[0xff, 0xfe, 0, 0]) {
                (&bytes[4..], true)
            } else {
                (bytes, charset == "UTF-32LE")
            };

            let mut text = String::new();
            for quad in body.as_chunks::<4>().0 {
                let unit = if little_endian { u32::from_le_bytes([quad[0], quad[1], quad[2], quad[3]]) } else { u32::from_be_bytes([quad[0], quad[1], quad[2], quad[3]]) };
                text.push(char::from_u32(unit).unwrap_or('\u{fffd}'));
            }

            if body.len() % 4 != 0 {
                text.push('\u{fffd}');
            }

            text
        }
        _ => unreachable!(),
    };

    Ok(text)
}

pub(crate) fn encode_text(text: &str, charset_name: &str) -> Result<Vec<u8>, String> {
    let charset = match canonical_charset(charset_name) {
        Some(c) => c,
        None => return Err(format!("java.nio.charset.UnsupportedCharsetException: {}", charset_name)),
    };

    let bytes = match charset {
        "UTF-8" => text.as_bytes().to_vec(),
        "ISO-8859-1" => text.chars().map(|c| if (c as u32) <= 0xff { c as u8 } else { b'?' }).collect(),
        "US-ASCII" => text.chars().map(|c| if (c as u32) <= 0x7f { c as u8 } else { b'?' }).collect(),
        "UTF-16BE" | "UTF-16LE" | "UTF-16" => {
            let mut out = Vec::new();
            if charset == "UTF-16" {
                out.extend_from_slice(&[0xfe, 0xff]);
            }

            for unit in text.encode_utf16() {
                out.extend_from_slice(&if charset == "UTF-16LE" { unit.to_le_bytes() } else { unit.to_be_bytes() });
            }

            out
        }
        "UTF-32BE" | "UTF-32LE" | "UTF-32" => {
            let mut out = Vec::new();
            if charset == "UTF-32" {
                out.extend_from_slice(&[0, 0, 0xfe, 0xff]);
            }

            for c in text.chars() {
                out.extend_from_slice(&if charset == "UTF-32LE" { (c as u32).to_le_bytes() } else { (c as u32).to_be_bytes() });
            }

            out
        }
        _ => unreachable!(),
    };

    Ok(bytes)
}

fn check_array_bounds(offset: i32, length: i32, capacity: usize) -> Result<(), String> {
    if offset < 0 || length < 0 || offset as i64 + length as i64 > capacity as i64 {
        return Err(ioobe());
    }

    Ok(())
}

fn check_relative(position: u32, limit: u32, width: u32, write: bool) -> Result<(), String> {
    if limit.saturating_sub(position) < width {
        if write {
            return Err("java.nio.BufferOverflowException".to_string());
        }

        return Err("java.nio.BufferUnderflowException".to_string());
    }

    Ok(())
}

fn check_absolute(index: i32, limit: u32, width: u32) -> Result<u32, String> {
    if index < 0 || index as i64 + width as i64 > limit as i64 {
        return Err(ioobe());
    }

    Ok(index as u32)
}

#[derive(Clone, Copy)]
struct BufState {
    arr: u32,
    offset: u32,
    position: u32,
    limit: u32,
    capacity: u32,
    le: u32,
    direct: u32,
    readonly: u32,
    short_backed: u32,
    mark: u32,
}

impl BufState {
    fn remaining(&self) -> u32 {
        self.limit.saturating_sub(self.position)
    }
}

fn buf_state(vm: &crate::vm::Vm, id: u32) -> Option<BufState> {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            if let Some(slots) = fields.buffer_state() {
                return Some(BufState { arr: slots[0], offset: slots[1], position: slots[2], limit: slots[3], capacity: slots[4], le: slots[5], direct: slots[6], readonly: slots[7], short_backed: slots[8], mark: slots[9] });
            }

            Some(BufState {
                arr: fields.get(crate::vm::FIELD_ARRAY).copied().unwrap_or(0),
                offset: fields.get(crate::vm::FIELD_OFFSET).copied().unwrap_or(0),
                position: fields.get(crate::vm::FIELD_POSITION).copied().unwrap_or(0),
                limit: fields.get(crate::vm::FIELD_LIMIT).copied().unwrap_or(0),
                capacity: fields.get(crate::vm::FIELD_CAPACITY).copied().unwrap_or(0),
                le: fields.get(crate::vm::FIELD_LE).copied().unwrap_or(0),
                direct: fields.get(crate::vm::FIELD_DIRECT).copied().unwrap_or(0),
                readonly: fields.get(crate::vm::FIELD_READONLY).copied().unwrap_or(0),
                short_backed: fields.get(crate::vm::FIELD_SHORT_BACKED).copied().unwrap_or(0),
                mark: fields.get(crate::vm::FIELD_MARK).copied().unwrap_or(0),
            })
        }
        _ => None,
    }
}

fn alloc_buffer(vm: &mut crate::vm::Vm, class_name: &str, state: BufState) -> u32 {
    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name(class_name),
        fields: crate::vm::InstanceFields::buffer([state.arr, state.offset, state.position, state.limit, state.capacity, state.le, state.direct, state.readonly, state.short_backed, state.mark]),
    })
}

fn set_buf_position(vm: &mut crate::vm::Vm, id: u32, position: u32) {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id)
        && !fields.set_buffer_position(position) {
        fields.insert(crate::vm::FIELD_POSITION.to_string(), position);
    }
}

fn copy_byte_range(vm: &mut crate::vm::Vm, src_id: u32, src_start: usize, dst_id: u32, dst_start: usize, len: usize) {
    vm.heap.copy_byte_range(src_id, src_start, dst_id, dst_start, len);
}

fn read_short(ctx: &NativeCall, state: BufState, index: u32) -> i16 {
    if state.short_backed == 1 {
        return match ctx.vm.heap.get(state.arr) {
            Some(DalvikObject::Array { data: ArrayData::Short(s), .. }) => s.get((state.offset + index) as usize).copied().unwrap_or(0),
            _ => 0,
        };
    }

    match ctx.vm.heap.get(state.arr) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
            let start = (state.offset + index * 2) as usize;
            let bytes = [b.get(start).copied().unwrap_or(0) as u8, b.get(start + 1).copied().unwrap_or(0) as u8];
            if state.le == 1 { i16::from_le_bytes(bytes) } else { i16::from_be_bytes(bytes) }
        }
        _ => 0,
    }
}

// CharBuffer state: hb/offset/position/limit/capacity plain fields are
// the historical shape, the underscored Buffer fields mirror them so the
// shared Buffer arms work on a CharBuffer receiver.
fn char_buffer_state(vm: &crate::vm::Vm, id: u32) -> Option<(u32, u32, u32, u32, u32)> {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let pick = |plain: &str, underscored: &str| {
                fields.get(underscored).copied().or_else(|| fields.get(plain).copied()).unwrap_or(0)
            };
            Some((
                fields.get("hb").copied().or_else(|| fields.get(crate::vm::FIELD_ARRAY).copied()).unwrap_or(0),
                pick("offset", crate::vm::FIELD_OFFSET),
                pick("position", crate::vm::FIELD_POSITION),
                pick("limit", crate::vm::FIELD_LIMIT),
                pick("capacity", crate::vm::FIELD_CAPACITY),
            ))
        }
        _ => None,
    }
}

fn alloc_char_buffer(vm: &mut crate::vm::Vm, hb: u32, offset: u32, position: u32, limit: u32, capacity: u32) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    fields.insert("hb".to_string(), hb);
    fields.insert("offset".to_string(), offset);
    fields.insert("position".to_string(), position);
    fields.insert("limit".to_string(), limit);
    fields.insert("capacity".to_string(), capacity);
    fields.insert(crate::vm::FIELD_ARRAY.to_string(), hb);
    fields.insert(crate::vm::FIELD_OFFSET.to_string(), offset);
    fields.insert(crate::vm::FIELD_POSITION.to_string(), position);
    fields.insert(crate::vm::FIELD_LIMIT.to_string(), limit);
    fields.insert(crate::vm::FIELD_CAPACITY.to_string(), capacity);
    fields.insert(crate::vm::FIELD_MARK.to_string(), 0);
    fields.insert(crate::vm::FIELD_READONLY.to_string(), 0);
    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/nio/CharBuffer;"),
        fields: fields.into(),
    })
}

fn set_char_position(vm: &mut crate::vm::Vm, id: u32, position: u32) {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.insert("position".to_string(), position);
        fields.insert(crate::vm::FIELD_POSITION.to_string(), position);
    }
}

fn read_shorts(ctx: &NativeCall, state: BufState, index: u32, count: usize) -> Vec<i16> {
    let mut values = Vec::with_capacity(count);
    if state.short_backed == 1 {
        if let Some(DalvikObject::Array { data: ArrayData::Short(s), .. }) = ctx.vm.heap.get(state.arr) {
            for i in 0..count {
                values.push(s.get((state.offset + index) as usize + i).copied().unwrap_or(0));
            }
        }
    } else if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(state.arr) {
        for i in 0..count {
            let start = (state.offset + (index as usize + i) as u32 * 2) as usize;
            let bytes = [b.get(start).copied().unwrap_or(0) as u8, b.get(start + 1).copied().unwrap_or(0) as u8];
            values.push(if state.le == 1 { i16::from_le_bytes(bytes) } else { i16::from_be_bytes(bytes) });
        }
    }

    values.resize(count, 0);
    values
}

fn write_shorts(vm: &mut crate::vm::Vm, state: BufState, index: u32, values: &[i16]) {
    if state.short_backed == 1 {
        if let Some(DalvikObject::Array { data: ArrayData::Short(s), .. }) = vm.heap.get_mut(state.arr) {
            let start = (state.offset + index) as usize;
            for (i, &value) in values.iter().enumerate() {
                if start + i < s.len() {
                    s[start + i] = value;
                }
            }
        }
    } else if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get_mut(state.arr) {
        for (i, &value) in values.iter().enumerate() {
            let start = (state.offset + (index as usize + i) as u32 * 2) as usize;
            let bytes = if state.le == 1 { value.to_le_bytes() } else { value.to_be_bytes() };
            if start + 1 < b.len() {
                b[start] = bytes[0] as i8;
                b[start + 1] = bytes[1] as i8;
            }
        }
    }
}

fn normalize_path_str(path_str: &str) -> String {
    let rooted = path_str.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path_str.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|&last| last != "..") {
                    parts.pop();
                } else if !rooted {
                    parts.push("..");
                }
            }
            _ => parts.push(part),
        }
    }

    if rooted {
        if parts.is_empty() { "/".to_string() } else { format!("/{}", parts.join("/")) }
    } else {
        parts.join("/")
    }
}

fn parent_path_str(path_str: &str) -> Option<String> {
    let trimmed = path_str.trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }

    match trimmed.rfind('/') {
        None => None,
        Some(0) => Some("/".to_string()),
        Some(idx) => {
            let parent = trimmed[..idx].trim_end_matches('/');
            if parent.is_empty() { Some("/".to_string()) } else { Some(parent.to_string()) }
        }
    }
}

fn file_name_str(path_str: &str) -> Option<String> {
    if path_str.is_empty() {
        return Some(String::new());
    }

    let trimmed = path_str.trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }

    match trimmed.rfind('/') {
        Some(idx) => Some(trimmed[idx + 1..].to_string()),
        None => Some(trimmed.to_string()),
    }
}

fn absolutize_path_str(path_str: &str) -> Result<String, String> {
    if path_str.starts_with('/') {
        return Ok(path_str.to_string());
    }

    let cwd = std::env::current_dir().map_err(|e| format!("java.io.IOError: {}", e))?;
    let cwd = guest_host_path(&cwd.to_string_lossy());
    if path_str.is_empty() {
        return Ok(cwd);
    }

    if cwd.ends_with('/') {
        Ok(format!("{}{}", cwd, path_str))
    } else {
        Ok(format!("{}/{}", cwd, path_str))
    }
}

fn percent_decode(text: &str) -> Result<String, String> {
    let raw = text.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            if i + 2 >= raw.len() {
                return Err("java.lang.IllegalArgumentException: malformed percent encoding".to_string());
            }

            let hex = std::str::from_utf8(&raw[i + 1..i + 3]).map_err(|_| "java.lang.IllegalArgumentException: malformed percent encoding".to_string())?;
            bytes.push(u8::from_str_radix(hex, 16).map_err(|_| "java.lang.IllegalArgumentException: malformed percent encoding".to_string())?);
            i += 3;
        } else {
            bytes.push(raw[i]);
            i += 1;
        }
    }

    String::from_utf8(bytes).map_err(|_| "java.lang.IllegalArgumentException: malformed percent encoding".to_string())
}

fn uri_to_path_str(uri: &str) -> Result<String, String> {
    let rest = match uri.strip_prefix("file:") {
        Some(rest) => rest,
        None => {
            match uri.split_once(':') {
                Some((scheme, _)) if !scheme.contains('/') => {
                    return Err(format!("java.nio.file.FileSystemNotFoundException: {}", scheme));
                }
                _ => return Err("java.lang.IllegalArgumentException: URI is not absolute".to_string()),
            }
        }
    };

    let path_part = if let Some(after_authority) = rest.strip_prefix("//") {
        match after_authority.find('/') {
            Some(idx) => {
                let authority = &after_authority[..idx];
                if !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost") {
                    return Err("java.lang.IllegalArgumentException: URI has an authority component".to_string());
                }

                &after_authority[idx..]
            }
            None => {
                if after_authority.is_empty() || after_authority.eq_ignore_ascii_case("localhost") {
                    "/"
                } else {
                    return Err("java.lang.IllegalArgumentException: URI has an authority component".to_string());
                }
            }
        }
    } else {
        rest
    };

    if !path_part.starts_with('/') {
        return Err("java.lang.IllegalArgumentException: URI is not hierarchical".to_string());
    }

    let path_part = path_part.split(['?', '#']).next().unwrap_or("");
    percent_decode(path_part)
}

fn option_names(ctx: &NativeCall, arg_index: usize) -> Result<Vec<String>, String> {
    if ctx.args.len() <= arg_index {
        return Ok(Vec::new());
    }

    let options_id = ctx.arg(arg_index);
    if options_id == 0 {
        return Err(npe());
    }

    if let Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) = ctx.vm.heap.get(options_id) {
        let mut names = Vec::with_capacity(ids.len());
        for &oid in ids {
            if oid == 0 {
                return Err(npe());
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(oid)
                && let Some(&name_id) = fields.get(crate::vm::FIELD_NAME)
                && let Some(name) = ctx.vm.heap.get_string(name_id) {
                names.push(name.to_string());
                continue;
            }

            return Err(npe());
        }

        return Ok(names);
    }

    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(options_id)
        && fields.coll.is_some() {
        let mut names = Vec::new();
        for i in 0..fields.coll_len() {
            let oid = fields.elem_ref(i).copied().unwrap_or(0);
            if oid == 0 {
                return Err(npe());
            }
            match ctx.vm.heap.get(oid) {
                Some(DalvikObject::Instance { fields: opt_fields, .. }) => {
                    match opt_fields.get(crate::vm::FIELD_NAME).and_then(|&name_id| ctx.vm.heap.get_string(name_id)) {
                        Some(name) => names.push(name.to_string()),
                        None => return Err(npe()),
                    }
                }
                _ => return Err(npe()),
            }
        }
        return Ok(names);
    }

    if let Some(DalvikObject::Instance { class_name, fields }) = ctx.vm.heap.get(options_id)
        && class_name.contains("Option")
        && let Some(&name_id) = fields.get(crate::vm::FIELD_NAME)
        && let Some(name) = ctx.vm.heap.get_string(name_id) {
        return Ok(vec![name.to_string()]);
    }

    Ok(Vec::new())
}

fn has_option(names: &[String], wanted: &str) -> bool {
    let wanted = wanted.replace('_', "");
    names.iter().any(|name| name.replace('_', "") == wanted)
}

fn effective_path(path_str: &str) -> &str {
    if path_str.is_empty() { "." } else { path_str }
}

fn map_fs_error(path_str: &str, error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => format!("java.nio.file.NoSuchFileException: {}", path_str),
        std::io::ErrorKind::AlreadyExists => format!("java.nio.file.FileAlreadyExistsException: {}", path_str),
        std::io::ErrorKind::PermissionDenied => format!("java.nio.file.AccessDeniedException: {}", path_str),
        std::io::ErrorKind::IsADirectory => format!("java.nio.file.FileSystemException: {}: Is a directory", path_str),
        std::io::ErrorKind::NotADirectory => format!("java.nio.file.NotDirectoryException: {}", path_str),
        std::io::ErrorKind::DirectoryNotEmpty => format!("java.nio.file.DirectoryNotEmptyException: {}", path_str),
        _ => format!("java.io.IOException: {}: {}", path_str, error),
    }
}

const MAX_BUFFER_BYTES: i32 = 512 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

fn read_file_capped(path: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("java.nio.file.NoSuchFileException: {}", path)
        } else {
            format!("java.io.IOException: {}: {}", path, e)
        }
    })?;

    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)
        .map_err(|e| format!("java.io.IOException: {}: {}", path, e))?;

    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err("java.lang.OutOfMemoryError: file too large".to_string());
    }

    Ok(bytes)
}

fn buffer_field(ctx: &NativeCall, id: u32, name: &str) -> u32 {
    match ctx.vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(name).copied().unwrap_or(0),
        _ => 0,
    }
}

fn option_named(ctx: &NativeCall, name: &str) -> bool {
    ctx.args.iter().any(|&a| {
        if let Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) = ctx.vm.heap.get(a) {
            return ids.iter().any(|&oid| {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(oid)
                    && let Some(&name_id) = fields.get(crate::vm::FIELD_NAME) {
                    return ctx.vm.heap.get_string(name_id).is_some_and(|found| found.replace('_', "") == name.replace('_', ""));
                }

                false
            });
        }

        false
    })
}


fn typed_buffer_elem_size(class: &str) -> usize {
    match class {
        "java/nio/LongBuffer" | "java/nio/DoubleBuffer" => 8,
        _ => 4,
    }
}

fn read_typed_elem(ctx: &NativeCall, state: BufState, index: u32) -> u64 {
    // Element size follows the receiver class through capacity in
    // elements against the byte backing length.
    let elem = if matches!(state.short_backed, 5 | 7) { 8 } else { 4 };
    match ctx.vm.heap.get(state.arr) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
            let start = (state.offset as usize) + index as usize * elem;
            let mut value = 0u64;
            for i in 0..elem {
                let byte = b.get(start + i).copied().unwrap_or(0) as u8;
                if state.le == 1 {
                    value |= (byte as u64) << (8 * i);
                } else {
                    value = (value << 8) | byte as u64;
                }
            }
            value
        }
        _ => 0,
    }
}

fn write_typed_elem(vm: &mut crate::vm::Vm, state: BufState, index: u32, value: u64) {
    let elem = if matches!(state.short_backed, 5 | 7) { 8 } else { 4 };
    if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get_mut(state.arr) {
        let start = (state.offset as usize) + index as usize * elem;
        for i in 0..elem {
            let shift = if state.le == 1 { 8 * i } else { 8 * (elem - 1 - i) };
            if start + i < b.len() {
                b[start + i] = (value >> shift) as u8 as i8;
            }
        }
    }
}

fn typed_array_values(ctx: &NativeCall, arr_id: u32) -> Vec<u64> {
    match ctx.vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Int(v), .. }) => v.iter().map(|&x| x as u32 as u64).collect(),
        Some(DalvikObject::Array { data: ArrayData::Long(v), .. }) => v.iter().map(|&x| x as u64).collect(),
        Some(DalvikObject::Array { data: ArrayData::Float(v), .. }) => v.iter().map(|x| x.to_bits() as u64).collect(),
        Some(DalvikObject::Array { data: ArrayData::Double(v), .. }) => v.iter().map(|x| x.to_bits()).collect(),
        _ => Vec::new(),
    }
}

fn typed_array_len(ctx: &NativeCall, arr_id: u32) -> usize {
    match ctx.vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data, .. }) => data.len(),
        _ => 0,
    }
}

fn write_typed_array_elem(vm: &mut crate::vm::Vm, arr_id: u32, index: usize, value: u64) {
    if let Some(DalvikObject::Array { data, .. }) = vm.heap.get_mut(arr_id) {
        match data {
            ArrayData::Int(v) => {
                if index < v.len() {
                    v[index] = value as u32 as i32;
                }
            }
            ArrayData::Long(v) => {
                if index < v.len() {
                    v[index] = value as i64;
                }
            }
            ArrayData::Float(v) => {
                if index < v.len() {
                    v[index] = f32::from_bits(value as u32);
                }
            }
            ArrayData::Double(v)
                if index < v.len() => {
                    v[index] = f64::from_bits(value);
                }
            _ => {}
        }
    }
}

fn alloc_typed_array(vm: &mut crate::vm::Vm, class: &str, values: &[u64]) -> u32 {
    let (element_type, data) = match class {
        "java/nio/LongBuffer" => ("J", ArrayData::Long(values.iter().map(|&v| v as i64).collect())),
        "java/nio/FloatBuffer" => ("F", ArrayData::Float(values.iter().map(|&v| f32::from_bits(v as u32)).collect())),
        "java/nio/DoubleBuffer" => ("D", ArrayData::Double(values.iter().map(|&v| f64::from_bits(v)).collect())),
        _ => ("I", ArrayData::Int(values.iter().map(|&v| v as u32 as i32).collect())),
    };
    vm.heap.alloc(DalvikObject::Array {
        element_type: crate::vm::intern_class_name(element_type),
        data,
    })
}

fn remaining_bytes(ctx: &NativeCall, state: BufState) -> Vec<i8> {
    match ctx.vm.heap.get(state.arr) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
            let start = ((state.offset + state.position) as usize).min(b.len());
            let end = ((state.offset + state.limit) as usize).min(b.len());
            b[start..end.max(start)].to_vec()
        }
        _ => Vec::new(),
    }
}

fn remaining_shorts(ctx: &NativeCall, state: BufState) -> Vec<i16> {
    read_shorts(ctx, state, state.position, state.remaining() as usize)
}

fn remaining_chars(ctx: &NativeCall, id: u32) -> Option<Vec<u16>> {
    let (hb, offset, pos, lim, _) = char_buffer_state(ctx.vm, id)?;
    match ctx.vm.heap.get(hb) {
        Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
            let start = ((offset + pos) as usize).min(chars.len());
            let end = ((offset + lim) as usize).min(chars.len());
            Some(chars[start..end.max(start)].to_vec())
        }
        _ => None,
    }
}

fn buffer_hash<T: Copy>(values: &[T], elem: impl Fn(T) -> i32) -> i32 {
    let mut hash: i32 = 1;
    for &value in values.iter().rev() {
        hash = hash.wrapping_mul(31).wrapping_add(elem(value));
    }
    hash
}

fn channel_flag(ctx: &NativeCall, id: u32, name: &str, default: bool) -> bool {
    match ctx.vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(name).map(|&v| v != 0).unwrap_or(default),
        _ => default,
    }
}

fn create_temp(dir: Option<String>, prefix: &str, suffix: &str, is_dir: bool) -> Result<String, String> {
    if prefix.contains(['/', '\\', '\0']) || suffix.contains(['/', '\\', '\0']) {
        return Err("java.lang.IllegalArgumentException: Invalid prefix or suffix".to_string());
    }
    let base = match dir {
        Some(dir) => dir,
        None => guest_host_path(&std::env::temp_dir().to_string_lossy()),
    };
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for _ in 0..100 {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let random = nanos ^ ((std::process::id() as u64) << 32) ^ n.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let name = format!("{}{}{}", prefix, random, suffix);
        let path = join_guest_path(&base, &name);
        let result = if is_dir {
            std::fs::create_dir(effective_path(&path))
        } else {
            std::fs::OpenOptions::new().write(true).create_new(true).open(effective_path(&path)).map(|_| ())
        };
        match result {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(map_fs_error(&path, &e)),
        }
    }
    Err("java.io.IOException: Unable to create temporary file".to_string())
}

fn glob_matches(glob: &str, name: &str) -> bool {
    // DirectoryStream glob subset: * and ? wildcards, rest literal.
    let g: Vec<char> = glob.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let (mut gi, mut ni, mut star, mut mark) = (0usize, 0usize, None::<usize>, 0usize);
    while ni < n.len() {
        if gi < g.len() && (g[gi] == '?' || g[gi] == n[ni]) {
            gi += 1;
            ni += 1;
        } else if gi < g.len() && g[gi] == '*' {
            star = Some(gi);
            gi += 1;
            mark = ni;
        } else if let Some(star_at) = star {
            gi = star_at + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while gi < g.len() && g[gi] == '*' {
        gi += 1;
    }
    gi == g.len()
}

pub fn invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/nio/ByteBuffer", "allocate") | ("java/nio/ByteBuffer", "allocateDirect") => {
            let cap_i32 = ctx.arg(0) as i32;
            if cap_i32 < 0 {
                return Some(Err("java.lang.IllegalArgumentException: Negative capacity".to_string()));
            }

            if cap_i32 > MAX_BUFFER_BYTES {
                return Some(Err("java.lang.OutOfMemoryError: capacity too large".to_string()));
            }

            let cap = cap_i32 as u32;
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(vec![0i8; cap as usize]),
            });

            let state = BufState { arr: arr_id, offset: 0, position: 0, limit: cap, capacity: cap, le: 0, direct: if ctx.method == "allocateDirect" { 1 } else { 0 }, readonly: 0, short_backed: 0, mark: 0 };
            let id = alloc_buffer(ctx.vm, "Ljava/nio/ByteBuffer;", state);

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/ByteBuffer", "wrap") => {
            let arr_id = ctx.arg(0);
            if arr_id == 0 {
                return Some(Err(npe()));
            }

            let len = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => return Some(Err(npe())),
            };

            let (offset, length) = if ctx.args.len() >= 3 {
                let off = ctx.arg_i32(1);
                let length = ctx.arg_i32(2);
                if let Err(e) = check_array_bounds(off, length, len) {
                    return Some(Err(e));
                }

                (off as u32, length as u32)
            } else {
                (0, len as u32)
            };

            let state = BufState { arr: arr_id, offset: 0, position: offset, limit: offset + length, capacity: len as u32, le: 0, direct: 0, readonly: 0, short_backed: 0, mark: 0 };
            let id = alloc_buffer(ctx.vm, "Ljava/nio/ByteBuffer;", state);

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/ByteBuffer", crate::vm::METHOD_GET)
        | ("java/nio/ByteBuffer", "getShort")
        | ("java/nio/ByteBuffer", "getChar")
        | ("java/nio/ByteBuffer", "getInt")
        | ("java/nio/ByteBuffer", "getFloat")
        | ("java/nio/ByteBuffer", "getLong")
        | ("java/nio/ByteBuffer", "getDouble") => {
            let this_id = ctx.this();
            let state = match buf_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Ok(Some(0))),
            };

            if ctx.shorty.starts_with('L') {
                let dst_id = ctx.arg(1);
                if dst_id == 0 {
                    return Some(Err(npe()));
                }

                let dst_len = match ctx.vm.heap.get(dst_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) => dst.len(),
                    _ => return Some(Err(npe())),
                };

                let (dst_off, length) = if ctx.args.len() >= 4 {
                    (ctx.arg_i32(2), ctx.arg_i32(3))
                } else {
                    (0, dst_len as i32)
                };

                if let Err(e) = check_array_bounds(dst_off, length, dst_len) {
                    return Some(Err(e));
                }

                if length as u32 > state.remaining() {
                    return Some(Err("java.nio.BufferUnderflowException".to_string()));
                }

                copy_byte_range(ctx.vm, state.arr, (state.offset + state.position) as usize, dst_id, dst_off as usize, length as usize);

                set_buf_position(ctx.vm, this_id, state.position + length as u32);
                return Some(Ok(Some(this_id as u64)));
            }

            let width: u32 = match ctx.method {
                "getShort" | "getChar" => 2,
                "getInt" | "getFloat" => 4,
                "getLong" | "getDouble" => 8,
                _ => 1,
            };

            let absolute = ctx.shorty.len() == 2;
            let index = if absolute {
                match check_absolute(ctx.arg_i32(1), state.limit, width) {
                    Ok(index) => index,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                if let Err(e) = check_relative(state.position, state.limit, width, false) {
                    return Some(Err(e));
                }

                state.position
            };

            let mut padded = [0u8; 8];
            if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(state.arr) {
                let start = (state.offset + index) as usize;
                if let Some(bytes) = b.get(start..start + width as usize) {
                    for (dst, &byte) in padded.iter_mut().zip(bytes) {
                        *dst = byte as u8;
                    }
                }
            }

            if !absolute {
                set_buf_position(ctx.vm, this_id, state.position + width);
            }
            let raw = if state.le == 1 { u64::from_le_bytes(padded) } else { u64::from_be_bytes(padded) >> (64 - 8 * width) };

            let ret = match width {
                1 => (raw as i8) as i32 as u64,
                2 if ctx.method == "getChar" => raw as u16 as u64,
                2 => (raw as i16) as i32 as u64,
                4 => raw as u32 as u64,
                _ => raw,
            };

            Some(Ok(Some(ret)))
        }

        ("java/nio/ShortBuffer", "wrap") => {
            let arr_id = ctx.arg(0);
            if arr_id == 0 {
                return Some(Err(npe()));
            }

            let len = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Short(sh), .. }) => sh.len(),
                _ => return Some(Err(npe())),
            };

            let (offset, length) = if ctx.args.len() >= 3 {
                let off = ctx.arg_i32(1);
                let length = ctx.arg_i32(2);
                if let Err(e) = check_array_bounds(off, length, len) {
                    return Some(Err(e));
                }

                (off as u32, length as u32)
            } else {
                (0, len as u32)
            };

            let state = BufState { arr: arr_id, offset: 0, position: offset, limit: offset + length, capacity: len as u32, le: 0, direct: 0, readonly: 0, short_backed: 1, mark: 0 };
            let id = alloc_buffer(ctx.vm, "Ljava/nio/ShortBuffer;", state);

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/ShortBuffer", "allocate") => {
            let cap_i32 = ctx.arg_i32(0);
            if cap_i32 < 0 {
                return Some(Err("java.lang.IllegalArgumentException: Negative capacity".to_string()));
            }

            if cap_i32 > MAX_BUFFER_BYTES / 2 {
                return Some(Err("java.lang.OutOfMemoryError: capacity too large".to_string()));
            }

            let cap = cap_i32 as u32;
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("S"),
                data: ArrayData::Short(vec![0i16; cap as usize]),
            });

            let state = BufState { arr: arr_id, offset: 0, position: 0, limit: cap, capacity: cap, le: 0, direct: 0, readonly: 0, short_backed: 1, mark: 0 };
            let id = alloc_buffer(ctx.vm, "Ljava/nio/ShortBuffer;", state);

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/IntBuffer", "allocate")
        | ("java/nio/LongBuffer", "allocate")
        | ("java/nio/FloatBuffer", "allocate")
        | ("java/nio/DoubleBuffer", "allocate") => {
            let cap_i32 = ctx.arg_i32(0);
            if cap_i32 < 0 {
                return Some(Err("java.lang.IllegalArgumentException: Negative capacity".to_string()));
            }
            let elem = typed_buffer_elem_size(ctx.class);
            if cap_i32 > MAX_BUFFER_BYTES / elem as i32 {
                return Some(Err("java.lang.OutOfMemoryError: capacity too large".to_string()));
            }
            let cap = cap_i32 as u32;
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(vec![0i8; cap as usize * elem]),
            });
            let state = BufState { arr: arr_id, offset: 0, position: 0, limit: cap, capacity: cap, le: 0, direct: 0, readonly: 0, short_backed: if elem == 8 { 5 } else { 4 }, mark: 0 };
            let class = format!("L{};", ctx.class);
            let id = alloc_buffer(ctx.vm, &class, state);
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/IntBuffer", "wrap")
        | ("java/nio/LongBuffer", "wrap")
        | ("java/nio/FloatBuffer", "wrap")
        | ("java/nio/DoubleBuffer", "wrap") => {
            let arr_id = ctx.arg(0);
            if arr_id == 0 {
                return Some(Err(npe()));
            }
            let values = typed_array_values(ctx, arr_id);
            let len = values.len();
            let (offset, length) = if ctx.args.len() >= 3 {
                let off = ctx.arg_i32(1);
                let length = ctx.arg_i32(2);
                if let Err(e) = check_array_bounds(off, length, len) {
                    return Some(Err(e));
                }
                (off as u32, length as u32)
            } else {
                (0, len as u32)
            };
            let elem = typed_buffer_elem_size(ctx.class);
            let byte_arr = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(vec![0i8; len * elem]),
            });
            let state = BufState { arr: byte_arr, offset: 0, position: offset, limit: offset + length, capacity: len as u32, le: 0, direct: 0, readonly: 0, short_backed: if elem == 8 { 5 } else { 4 }, mark: 0 };
            for (index, value) in values.iter().enumerate() {
                write_typed_elem(ctx.vm, state, index as u32, *value);
            }
            let class = format!("L{};", ctx.class);
            let id = alloc_buffer(ctx.vm, &class, state);
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/IntBuffer", crate::vm::METHOD_GET)
        | ("java/nio/LongBuffer", crate::vm::METHOD_GET)
        | ("java/nio/FloatBuffer", crate::vm::METHOD_GET)
        | ("java/nio/DoubleBuffer", crate::vm::METHOD_GET) => {
            let this_id = ctx.this();
            let state = match buf_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Err(npe())),
            };
            if ctx.shorty.starts_with('L') {
                let dst_id = ctx.arg(1);
                if dst_id == 0 {
                    return Some(Err(npe()));
                }
                let total = typed_array_len(ctx, dst_id);
                let (off, len) = if ctx.args.len() >= 4 {
                    match check_array_bounds(ctx.arg_i32(2), ctx.arg_i32(3), total) {
                        Ok(()) => (ctx.arg(2) as usize, ctx.arg(3) as usize),
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    (0, total)
                };
                if len as u32 > state.remaining() {
                    return Some(Err("java.nio.BufferUnderflowException".to_string()));
                }
                for i in 0..len {
                    let value = read_typed_elem(ctx, state, state.position + i as u32);
                    write_typed_array_elem(ctx.vm, dst_id, off + i, value);
                }
                set_buf_position(ctx.vm, this_id, state.position + len as u32);
                return Some(Ok(Some(this_id as u64)));
            }
            let index = if ctx.args.len() >= 2 {
                let index = ctx.arg_i32(1);
                if index < 0 || index as u32 >= state.limit {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }
                index as u32
            } else {
                if state.remaining() == 0 {
                    return Some(Err("java.nio.BufferUnderflowException".to_string()));
                }
                let index = state.position;
                set_buf_position(ctx.vm, this_id, state.position + 1);
                index
            };
            Some(Ok(Some(read_typed_elem(ctx, state, index))))
        }

        ("java/nio/IntBuffer", "put")
        | ("java/nio/LongBuffer", "put")
        | ("java/nio/FloatBuffer", "put")
        | ("java/nio/DoubleBuffer", "put") => {
            let this_id = ctx.this();
            let state = match buf_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Err(npe())),
            };
            if state.readonly == 1 {
                return Some(Err(readonly_err()));
            }
            let sig = ctx.sig.unwrap_or("");
            if sig.starts_with("([") {
                let src_id = ctx.arg(1);
                if src_id == 0 {
                    return Some(Err(npe()));
                }
                let values = typed_array_values(ctx, src_id);
                let (off, len) = if ctx.args.len() >= 4 {
                    match check_array_bounds(ctx.arg_i32(2), ctx.arg_i32(3), values.len()) {
                        Ok(()) => (ctx.arg(2) as usize, ctx.arg(3) as usize),
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    (0, values.len())
                };
                if len as u32 > state.remaining() {
                    return Some(Err("java.nio.BufferOverflowException".to_string()));
                }
                for i in 0..len {
                    write_typed_elem(ctx.vm, state, state.position + i as u32, values[off + i]);
                }
                set_buf_position(ctx.vm, this_id, state.position + len as u32);
                return Some(Ok(Some(this_id as u64)));
            }
            if sig.starts_with("(Ljava/nio/") {
                let src_id = ctx.arg(1);
                let src_state = match buf_state(ctx.vm, src_id) {
                    Some(state) => state,
                    None => return Some(Err(npe())),
                };
                let count = src_state.remaining();
                if count > state.remaining() {
                    return Some(Err("java.nio.BufferOverflowException".to_string()));
                }
                for i in 0..count {
                    let value = read_typed_elem(ctx, src_state, src_state.position + i);
                    write_typed_elem(ctx.vm, state, state.position + i, value);
                }
                set_buf_position(ctx.vm, src_id, src_state.limit);
                set_buf_position(ctx.vm, this_id, state.position + count);
                return Some(Ok(Some(this_id as u64)));
            }
            let wide = typed_buffer_elem_size(ctx.class) == 8;
            if ctx.args.len() >= 3 && !wide {
                let index = ctx.arg_i32(1);
                if index < 0 || index as u32 >= state.limit {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }
                write_typed_elem(ctx.vm, state, index as u32, ctx.arg(2) as u64);
                return Some(Ok(Some(this_id as u64)));
            }
            if ctx.args.len() >= 4 && wide {
                let index = ctx.arg_i32(1);
                if index < 0 || index as u32 >= state.limit {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }
                write_typed_elem(ctx.vm, state, index as u32, ctx.arg_u64(2));
                return Some(Ok(Some(this_id as u64)));
            }
            if state.remaining() == 0 {
                return Some(Err("java.nio.BufferOverflowException".to_string()));
            }
            let value = if wide { ctx.arg_u64(1) } else { ctx.arg(1) as u64 };
            write_typed_elem(ctx.vm, state, state.position, value);
            set_buf_position(ctx.vm, this_id, state.position + 1);
            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/IntBuffer", "array")
        | ("java/nio/LongBuffer", "array")
        | ("java/nio/FloatBuffer", "array")
        | ("java/nio/DoubleBuffer", "array") => {
            let this_id = ctx.this();
            let state = match buf_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Err(npe())),
            };
            if state.readonly == 1 {
                return Some(Err(readonly_err()));
            }
            if state.direct == 1 || matches!(state.short_backed, 6 | 7) {
                return Some(Err("java.lang.UnsupportedOperationException".to_string()));
            }
            let values: Vec<u64> = (0..state.capacity).map(|i| read_typed_elem(ctx, state, i)).collect();
            let id = alloc_typed_array(ctx.vm, ctx.class, &values);
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/IntBuffer", "hasArray")
        | ("java/nio/LongBuffer", "hasArray")
        | ("java/nio/FloatBuffer", "hasArray")
        | ("java/nio/DoubleBuffer", "hasArray") => {
            let state = buf_state(ctx.vm, ctx.this());
            let has = state.map(|s| s.direct == 0 && s.readonly == 0 && matches!(s.short_backed, 4 | 5)).unwrap_or(false);
            Some(Ok(Some(if has { 1 } else { 0 })))
        }

        ("java/nio/IntBuffer", "arrayOffset")
        | ("java/nio/LongBuffer", "arrayOffset")
        | ("java/nio/FloatBuffer", "arrayOffset")
        | ("java/nio/DoubleBuffer", "arrayOffset") => {
            let state = match buf_state(ctx.vm, ctx.this()) {
                Some(state) => state,
                None => return Some(Err(npe())),
            };
            if state.readonly == 1 {
                return Some(Err(readonly_err()));
            }
            if state.direct == 1 || matches!(state.short_backed, 6 | 7) {
                return Some(Err("java.lang.UnsupportedOperationException".to_string()));
            }
            Some(Ok(Some(0)))
        }

        ("java/nio/IntBuffer", "isDirect")
        | ("java/nio/LongBuffer", "isDirect")
        | ("java/nio/FloatBuffer", "isDirect")
        | ("java/nio/DoubleBuffer", "isDirect") => {
            let state = buf_state(ctx.vm, ctx.this());
            Some(Ok(Some(state.map(|s| s.direct as u64).unwrap_or(0))))
        }

        ("java/nio/IntBuffer", "isReadOnly")
        | ("java/nio/LongBuffer", "isReadOnly")
        | ("java/nio/FloatBuffer", "isReadOnly")
        | ("java/nio/DoubleBuffer", "isReadOnly") => {
            let state = buf_state(ctx.vm, ctx.this());
            Some(Ok(Some(state.map(|s| s.readonly as u64).unwrap_or(0))))
        }

        ("java/nio/ByteBuffer", "asShortBuffer")
        | ("java/nio/ByteBuffer", "asIntBuffer")
        | ("java/nio/ByteBuffer", "asLongBuffer")
        | ("java/nio/ByteBuffer", "asFloatBuffer")
        | ("java/nio/ByteBuffer", "asDoubleBuffer") => {
            let this_id = ctx.this();
            let state = match buf_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Ok(Some(0))),
            };

            let (elem, backing, class_name): (u32, u32, &str) = match ctx.method {
                "asShortBuffer" => (2, 0, "Ljava/nio/ShortBuffer;"),
                "asIntBuffer" => (4, 6, "Ljava/nio/IntBuffer;"),
                "asLongBuffer" => (8, 7, "Ljava/nio/LongBuffer;"),
                "asFloatBuffer" => (4, 6, "Ljava/nio/FloatBuffer;"),
                _ => (8, 7, "Ljava/nio/DoubleBuffer;"),
            };
            let view_cap = state.remaining() / elem;
            let view = BufState { arr: state.arr, offset: state.offset + state.position, position: 0, limit: view_cap, capacity: view_cap, le: state.le, direct: state.direct, readonly: state.readonly, short_backed: backing, mark: 0 };
            let id = alloc_buffer(ctx.vm, class_name, view);

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/ShortBuffer", crate::vm::METHOD_GET) => {
            let this_id = ctx.this();
            let state = match buf_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Ok(Some(0))),
            };

            if ctx.shorty.starts_with('L') {
                let dst_id = ctx.arg(1);
                if dst_id == 0 {
                    return Some(Err(npe()));
                }

                let dst_len = match ctx.vm.heap.get(dst_id) {
                    Some(DalvikObject::Array { data: ArrayData::Short(dst), .. }) => dst.len(),
                    _ => return Some(Err(npe())),
                };

                let (dst_off, length) = if ctx.args.len() >= 4 {
                    (ctx.arg_i32(2), ctx.arg_i32(3))
                } else {
                    (0, dst_len as i32)
                };

                if let Err(e) = check_array_bounds(dst_off, length, dst_len) {
                    return Some(Err(e));
                }

                if length as u32 > state.remaining() {
                    return Some(Err("java.nio.BufferUnderflowException".to_string()));
                }

                let values = read_shorts(ctx, state, state.position, length as usize);
                if let Some(DalvikObject::Array { data: ArrayData::Short(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                    dst[dst_off as usize..dst_off as usize + values.len()].copy_from_slice(&values);
                }

                set_buf_position(ctx.vm, this_id, state.position + length as u32);
                return Some(Ok(Some(this_id as u64)));
            }

            let absolute = ctx.shorty == "SI";
            let index = if absolute {
                match check_absolute(ctx.arg_i32(1), state.limit, 1) {
                    Ok(index) => index,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                if let Err(e) = check_relative(state.position, state.limit, 1, false) {
                    return Some(Err(e));
                }

                state.position
            };

            let value = read_short(ctx, state, index);
            if !absolute {
                set_buf_position(ctx.vm, this_id, state.position + 1);
            }

            Some(Ok(Some((value as i32) as u64)))
        }

        ("java/nio/ShortBuffer", crate::vm::METHOD_PUT) => {
            let this_id = ctx.this();
            let state = match buf_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Ok(Some(this_id as u64))),
            };

            if state.readonly == 1 {
                return Some(Err(readonly_err()));
            }

            if ctx.shorty == "LIS" {
                return Some(short_buffer_put_absolute(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state));
            }

            if ctx.shorty == "LS" {
                return Some(short_buffer_put(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state));
            }

            let src_id = ctx.arg(1);
            if src_id == 0 {
                return Some(Err(npe()));
            }

            if let Some(DalvikObject::Array { data: ArrayData::Short(src), .. }) = ctx.vm.heap.get(src_id) {
                let src_len = src.len();
                let (src_off, length) = if ctx.args.len() >= 4 {
                    (ctx.arg_i32(2), ctx.arg_i32(3))
                } else {
                    (0, src_len as i32)
                };

                if let Err(e) = check_array_bounds(src_off, length, src_len) {
                    return Some(Err(e));
                }

                if length as u32 > state.remaining() {
                    return Some(Err("java.nio.BufferOverflowException".to_string()));
                }

                let values: Vec<i16> = match ctx.vm.heap.get(src_id) {
                    Some(DalvikObject::Array { data: ArrayData::Short(src), .. }) => src[src_off as usize..src_off as usize + length as usize].to_vec(),
                    _ => Vec::new(),
                };

                write_shorts(ctx.vm, state, state.position, &values);
                set_buf_position(ctx.vm, this_id, state.position + length as u32);
                return Some(Ok(Some(this_id as u64)));
            }

            if src_id == this_id {
                return Some(Err("java.lang.IllegalArgumentException: The source buffer is this buffer".to_string()));
            }

            let src_state = match buf_state(ctx.vm, src_id) {
                Some(src_state) => src_state,
                None => return Some(Err(npe())),
            };

            let count = src_state.remaining();
            if count > state.remaining() {
                return Some(Err("java.nio.BufferOverflowException".to_string()));
            }

            let values = read_shorts(ctx, src_state, src_state.position, count as usize);
            write_shorts(ctx.vm, state, state.position, &values);
            set_buf_position(ctx.vm, this_id, state.position + count);
            set_buf_position(ctx.vm, src_id, src_state.limit);

            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer", "order") => {
            let this_id = ctx.this();
            if ctx.shorty == "LL" || (ctx.shorty.is_empty() && ctx.args.len() > 1) {
                let order_id = ctx.arg(1);
                if order_id == 0 {
                    return Some(Err(npe()));
                }

                let is_le = match ctx.vm.heap.get(order_id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        let by_name = fields.get(crate::vm::FIELD_NAME).and_then(|&name_id| ctx.vm.heap.get_string(name_id)) == Some("LITTLE_ENDIAN");
                        by_name || fields.get(crate::vm::FIELD_ORDINAL).copied().unwrap_or(0) == 1
                    }
                    _ => false,
                };

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert(crate::vm::FIELD_LE.to_string(), if is_le { 1 } else { 0 });
                }

                Some(Ok(Some(this_id as u64)))
            } else {
                let is_le = buf_state(ctx.vm, this_id).is_some_and(|state| state.le == 1);
                let ord_field = if is_le { "LITTLE_ENDIAN" } else { "BIG_ENDIAN" };
                let val = ctx.vm.get_static_field("Ljava/nio/ByteOrder;", ord_field);
                if val != 0 {
                    return Some(Ok(Some(val)));
                }

                let name_id = ctx.vm.heap.alloc_string(ord_field);
                let mut fields = crate::hash::InternalMap::default();
                fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
                fields.insert(crate::vm::FIELD_ORDINAL.to_string(), if is_le { 1 } else { 0 });
                let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/nio/ByteOrder;"),
                    fields: fields.into(),
                });

                Some(Ok(Some(id as u64)))
            }
        }

        ("java/nio/ByteBuffer" | "java/nio/ShortBuffer", "array")
        | ("java/nio/ByteBuffer" | "java/nio/ShortBuffer", "arrayOffset")
        | ("java/nio/ByteBuffer" | "java/nio/ShortBuffer", "hasArray")
        | ("java/nio/ByteBuffer" | "java/nio/ShortBuffer", "isDirect")
        | ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer", "isReadOnly") => {
            let this_id = ctx.this();
            let state = match buf_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Ok(Some(0))),
            };

            let accessible = state.direct == 0 && (ctx.class == "java/nio/ByteBuffer" || state.short_backed == 1);
            let has_array = accessible && state.readonly == 0;

            match ctx.method {
                "hasArray" => Some(Ok(Some(if has_array { 1 } else { 0 }))),
                "isDirect" => Some(Ok(Some(state.direct as u64))),
                "isReadOnly" => Some(Ok(Some(state.readonly as u64))),
                _ => {
                    if state.readonly == 1 && accessible {
                        return Some(Err(readonly_err()));
                    }

                    if !has_array {
                        return Some(Err("java.lang.UnsupportedOperationException".to_string()));
                    }

                    if ctx.method == "array" {
                        Some(Ok(Some(state.arr as u64)))
                    } else {
                        Some(Ok(Some(state.offset as u64)))
                    }
                }
            }
        }

        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer" | "java/nio/CharBuffer", "position") => {
            let this_id = ctx.this();
            if ctx.shorty.starts_with("LI") || ctx.shorty == "VI" {
                let pos = ctx.arg(1) as i32;
                let limit = buffer_field(ctx, this_id, crate::vm::FIELD_LIMIT) as i32;
                if pos < 0 || pos > limit {
                    return Some(Err("java.lang.IllegalArgumentException: Invalid position".to_string()));
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert(crate::vm::FIELD_POSITION.to_string(), pos as u32);
                    fields.insert("position".to_string(), pos as u32);
                    if fields.get(crate::vm::FIELD_MARK).copied().unwrap_or(0) > pos as u32 + 1 {
                        fields.insert(crate::vm::FIELD_MARK.to_string(), 0);
                    }
                }

                Some(Ok(Some(this_id as u64)))
            } else {
                Some(buffer_position(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state))
            }
        }

        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer" | "java/nio/CharBuffer", "limit") => {
            let this_id = ctx.this();
            if ctx.shorty.starts_with("LI") || ctx.shorty == "VI" {
                let lim = ctx.arg(1) as i32;
                let capacity = buffer_field(ctx, this_id, crate::vm::FIELD_CAPACITY) as i32;
                if lim < 0 || lim > capacity {
                    return Some(Err("java.lang.IllegalArgumentException: Invalid limit".to_string()));
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert(crate::vm::FIELD_LIMIT.to_string(), lim as u32);
                    fields.insert("limit".to_string(), lim as u32);
                    if fields.get(crate::vm::FIELD_MARK).copied().unwrap_or(0) > lim as u32 + 1 {
                        fields.insert(crate::vm::FIELD_MARK.to_string(), 0);
                    }
                    let pos = fields.get(crate::vm::FIELD_POSITION).copied().unwrap_or(0);
                    if pos > lim as u32 {
                        fields.insert(crate::vm::FIELD_POSITION.to_string(), lim as u32);
                        fields.insert("position".to_string(), lim as u32);
                    }
                }

                Some(Ok(Some(this_id as u64)))
            } else {
                Some(buffer_limit(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state))
            }
        }

        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer" | "java/nio/CharBuffer", "capacity") => Some(buffer_capacity(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer", "remaining") => Some(buffer_remaining(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer", "hasRemaining") => Some(buffer_has_remaining(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer" | "java/nio/CharBuffer", "rewind")
        | ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer" | "java/nio/CharBuffer", "flip") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                if ctx.identity.method == "flip" {
                    let pos = fields.get(crate::vm::FIELD_POSITION).copied().unwrap_or(0);
                    fields.insert(crate::vm::FIELD_LIMIT.to_string(), pos);
                    fields.insert("limit".to_string(), pos);
                }

                fields.insert(crate::vm::FIELD_POSITION.to_string(), 0);
                fields.insert("position".to_string(), 0);
                fields.insert(crate::vm::FIELD_MARK.to_string(), 0);
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer" | "java/nio/CharBuffer", crate::vm::METHOD_CLEAR) => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cap = fields.get(crate::vm::FIELD_CAPACITY).copied().unwrap_or(0);
                fields.insert(crate::vm::FIELD_POSITION.to_string(), 0);
                fields.insert("position".to_string(), 0);
                fields.insert(crate::vm::FIELD_LIMIT.to_string(), cap);
                fields.insert("limit".to_string(), cap);
                fields.insert(crate::vm::FIELD_MARK.to_string(), 0);
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer" | "java/nio/CharBuffer", "mark") | ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer" | "java/nio/CharBuffer", "reset") => {
            let this_id = ctx.this();
            if ctx.method == "mark" {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    let pos = fields.get(crate::vm::FIELD_POSITION).copied().unwrap_or(0);
                    fields.insert(crate::vm::FIELD_MARK.to_string(), pos + 1);
                }
                Some(Ok(Some(this_id as u64)))
            } else {
                let mark = match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_MARK).copied().unwrap_or(0),
                    _ => 0,
                };
                if mark == 0 {
                    return Some(Err("java.nio.InvalidMarkException".to_string()));
                }
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert(crate::vm::FIELD_POSITION.to_string(), mark - 1);
                    fields.insert("position".to_string(), mark - 1);
                }
                Some(Ok(Some(this_id as u64)))
            }
        }

        ("java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer", "compact") => {
            let this_id = ctx.this();
            let state = match buf_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Ok(Some(0))),
            };

            if state.readonly == 1 {
                return Some(Err(readonly_err()));
            }

            let remaining = state.remaining();
            if matches!(ctx.class, "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer") {
                let values: Vec<u64> = (0..remaining).map(|i| read_typed_elem(ctx, state, state.position + i)).collect();
                for (i, value) in values.into_iter().enumerate() {
                    write_typed_elem(ctx.vm, state, i as u32, value);
                }
            } else if ctx.class == "java/nio/ShortBuffer" {
                let values = read_shorts(ctx, state, state.position, remaining as usize);
                write_shorts(ctx.vm, state, 0, &values);
            } else if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(state.arr) {
                let src_start = ((state.offset + state.position) as usize).min(b.len());
                let count = (remaining as usize).min(b.len().saturating_sub(src_start));
                let dst_start = (state.offset as usize).min(b.len());
                b.copy_within(src_start..src_start + count, dst_start);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_POSITION.to_string(), remaining);
                fields.insert(crate::vm::FIELD_LIMIT.to_string(), state.capacity);
                fields.insert(crate::vm::FIELD_MARK.to_string(), 0);
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer", "slice") => {
            let this_id = ctx.this();
            let state = match buf_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Ok(Some(0))),
            };

            let (index, length) = if ctx.args.len() >= 3 {
                let index = ctx.arg_i32(1);
                let length = ctx.arg_i32(2);
                if let Err(e) = check_array_bounds(index, length, state.capacity as usize) {
                    return Some(Err(e));
                }

                (index as u32, length as u32)
            } else {
                (state.position, state.remaining())
            };

            let unit = match ctx.class {
                "java/nio/ShortBuffer" if state.short_backed == 0 => 2,
                "java/nio/IntBuffer" | "java/nio/FloatBuffer" => 4,
                "java/nio/LongBuffer" | "java/nio/DoubleBuffer" => 8,
                _ => 1,
            };
            let view = BufState { offset: state.offset + index * unit, position: 0, limit: length, capacity: length, mark: 0, ..state };
            let class_name = format!("L{};", ctx.class);
            let id = alloc_buffer(ctx.vm, &class_name, view);

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer", "duplicate")
        | ("java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer", "asReadOnlyBuffer") => {
            let this_id = ctx.this();
            let state = match buf_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Ok(Some(0))),
            };

            let view = BufState { readonly: if ctx.method == "asReadOnlyBuffer" { 1 } else { state.readonly }, ..state };
            let class_name = format!("L{};", ctx.class);
            let id = alloc_buffer(ctx.vm, &class_name, view);

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer" | "java/nio/CharBuffer", crate::vm::METHOD_COMPARE_TO)
        | ("java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer" | "java/nio/CharBuffer", crate::vm::METHOD_EQUALS)
        | ("java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer" | "java/nio/LongBuffer" | "java/nio/FloatBuffer" | "java/nio/DoubleBuffer" | "java/nio/CharBuffer", crate::vm::METHOD_HASH_CODE) => {
            let this_id = ctx.this();
            // Remaining elements as i64 keys: signed byte/short/int/long,
            // char, and float/double bit patterns (equals/hashCode use
            // bits; compareTo orders float/double by value below).
            let elems = |ctx: &NativeCall, id: u32| -> Option<Vec<i64>> {
                if ctx.class == "java/nio/CharBuffer" {
                    return remaining_chars(ctx, id).map(|v| v.into_iter().map(|c| c as i64).collect());
                }
                let state = buf_state(ctx.vm, id)?;
                Some(match ctx.class {
                    "java/nio/ByteBuffer" => remaining_bytes(ctx, state).into_iter().map(|b| b as i64).collect(),
                    "java/nio/ShortBuffer" => remaining_shorts(ctx, state).into_iter().map(|v| v as i64).collect(),
                    _ => (0..state.remaining()).map(|i| read_typed_elem(ctx, state, state.position + i) as i64).collect(),
                })
            };
            let mine = match elems(ctx, this_id) {
                Some(values) => values,
                None => return Some(Err(npe())),
            };
            if ctx.method == crate::vm::METHOD_HASH_CODE {
                let hash = buffer_hash(&mine, |v| match ctx.class {
                    "java/nio/LongBuffer" | "java/nio/DoubleBuffer" => (v ^ (v >> 32)) as i32,
                    _ => v as i32,
                });
                return Some(Ok(Some(hash as u32 as u64)));
            }
            let other_id = ctx.arg(1);
            if ctx.method == crate::vm::METHOD_EQUALS {
                if other_id == this_id {
                    return Some(Ok(Some(1)));
                }
                let other_class = match ctx.vm.heap.get(other_id) {
                    Some(DalvikObject::Instance { class_name, .. }) => crate::native::common::clean_class_name(class_name).to_string(),
                    _ => return Some(Ok(Some(0))),
                };
                let same_type = other_class == ctx.class
                    || (ctx.class == "java/nio/ByteBuffer" && other_class == "java/nio/MappedByteBuffer");
                if !same_type {
                    return Some(Ok(Some(0)));
                }
                let theirs = match elems(ctx, other_id) {
                    Some(values) => values,
                    None => return Some(Ok(Some(0))),
                };
                // Float/double NaN payloads compare equal by bits in
                // equals only through floatToIntBits canonicalization.
                let canon = |values: &[i64]| -> Vec<i64> {
                    match ctx.class {
                        "java/nio/FloatBuffer" => values.iter().map(|&v| {
                            let f = f32::from_bits(v as u32);
                            if f.is_nan() { 0x7fc0_0000 } else if f == 0.0 { 0 } else { v }
                        }).collect(),
                        "java/nio/DoubleBuffer" => values.iter().map(|&v| {
                            let d = f64::from_bits(v as u64);
                            if d.is_nan() { 0x7ff8_0000_0000_0000u64 as i64 } else if d == 0.0 { 0 } else { v }
                        }).collect(),
                        _ => values.to_vec(),
                    }
                };
                return Some(Ok(Some(if canon(&mine) == canon(&theirs) { 1 } else { 0 })));
            }
            if other_id == 0 {
                return Some(Err(npe()));
            }
            let theirs = match elems(ctx, other_id) {
                Some(values) => values,
                None => return Some(Err(npe())),
            };
            let mut res = mine.len() as i32 - theirs.len() as i32;
            for (a, b) in mine.iter().zip(theirs.iter()) {
                if a == b {
                    continue;
                }
                if ctx.class == "java/nio/FloatBuffer"
                    && f32::from_bits(*a as u32).is_nan() && f32::from_bits(*b as u32).is_nan() {
                    continue;
                }
                if ctx.class == "java/nio/DoubleBuffer"
                    && f64::from_bits(*a as u64).is_nan() && f64::from_bits(*b as u64).is_nan() {
                    continue;
                }
                res = match ctx.class {
                    "java/nio/FloatBuffer" => f32::from_bits(*a as u32).total_cmp(&f32::from_bits(*b as u32)) as i32,
                    "java/nio/DoubleBuffer" => f64::from_bits(*a as u64).total_cmp(&f64::from_bits(*b as u64)) as i32,
                    "java/nio/IntBuffer" | "java/nio/LongBuffer" => a.cmp(b) as i32,
                    _ => (*a - *b) as i32,
                };
                break;
            }
            Some(Ok(Some(res as u32 as u64)))
        }

        ("java/nio/ByteBuffer", crate::vm::METHOD_PUT) => {
            let this_id = ctx.this();
            let state = match buf_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Ok(Some(this_id as u64))),
            };

            if state.readonly == 1 {
                return Some(Err(readonly_err()));
            }

            if ctx.shorty == "LIB" {
                return Some(byte_buffer_put_byte_absolute(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state));
            }

            if ctx.shorty == "LB" {
                return Some(byte_buffer_put_byte(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state));
            }

            let src_id = ctx.arg(1);
            if src_id == 0 {
                return Some(Err(npe()));
            }

            if let Some(DalvikObject::Array { data: ArrayData::Byte(src), .. }) = ctx.vm.heap.get(src_id) {
                let src_len = src.len();
                let (src_off, length) = if ctx.args.len() >= 4 {
                    (ctx.arg_i32(2), ctx.arg_i32(3))
                } else {
                    (0, src_len as i32)
                };

                if let Err(e) = check_array_bounds(src_off, length, src_len) {
                    return Some(Err(e));
                }

                if length as u32 > state.remaining() {
                    return Some(Err("java.nio.BufferOverflowException".to_string()));
                }

                copy_byte_range(ctx.vm, src_id, src_off as usize, state.arr, (state.offset + state.position) as usize, length as usize);

                set_buf_position(ctx.vm, this_id, state.position + length as u32);
                return Some(Ok(Some(this_id as u64)));
            }

            if src_id == this_id {
                return Some(Err("java.lang.IllegalArgumentException: The source buffer is this buffer".to_string()));
            }

            let src_state = match buf_state(ctx.vm, src_id) {
                Some(src_state) => src_state,
                None => return Some(Err(npe())),
            };

            let count = src_state.remaining();
            if count > state.remaining() {
                return Some(Err("java.nio.BufferOverflowException".to_string()));
            }

            copy_byte_range(ctx.vm, src_state.arr, (src_state.offset + src_state.position) as usize, state.arr, (state.offset + state.position) as usize, count as usize);

            set_buf_position(ctx.vm, this_id, state.position + count);
            set_buf_position(ctx.vm, src_id, src_state.limit);

            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/ByteBuffer", "putShort")
        | ("java/nio/ByteBuffer", "putChar")
        | ("java/nio/ByteBuffer", "putInt")
        | ("java/nio/ByteBuffer", "putFloat")
        | ("java/nio/ByteBuffer", "putLong")
        | ("java/nio/ByteBuffer", "putDouble") => {
            let absolute = matches!(ctx.shorty, "LIS" | "LIC" | "LII" | "LIF" | "LIJ" | "LID");
            Some(match (ctx.method, absolute) {
                ("putShort" | "putChar", false) => byte_buffer_put_width::<2, false>(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state),
                ("putShort" | "putChar", true) => byte_buffer_put_width::<2, true>(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state),
                ("putInt" | "putFloat", false) => byte_buffer_put_width::<4, false>(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state),
                ("putInt" | "putFloat", true) => byte_buffer_put_width::<4, true>(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state),
                (_, false) => byte_buffer_put_width::<8, false>(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state),
                (_, true) => byte_buffer_put_width::<8, true>(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state),
            })
        }

        ("java/nio/channels/FileChannel", "position") => {
            let this_id = ctx.this();
            let raf_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("raf").copied().unwrap_or(0),
                _ => 0,
            };

            if buffer_field(ctx, this_id, crate::vm::FIELD_CLOSED) != 0 || buffer_field(ctx, raf_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.nio.channels.ClosedChannelException".to_string()));
            }

            if ctx.shorty.starts_with("LJ") || ctx.shorty == "VJ" {
                let pos = ctx.arg_u64(1);
                if (pos as i64) < 0 {
                    return Some(Err("java.lang.IllegalArgumentException: Negative position".to_string()));
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(raf_id) {
                    fields.insert(crate::vm::FIELD_POS.to_string(), (pos & 0xffffffff) as u32);
                    fields.insert(crate::vm::FIELD_POS_HI.to_string(), (pos >> 32) as u32);
                }

                Some(Ok(Some(this_id as u64)))
            } else {
                let pos = match ctx.vm.heap.get(raf_id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        let low = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as u64;
                        let high = fields.get(crate::vm::FIELD_POS_HI).copied().unwrap_or(0) as u64;

                        low | (high << 32)
                    }
                    _ => 0,
                };

                Some(Ok(Some(pos)))
            }
        }

        ("java/nio/channels/FileChannel", crate::vm::METHOD_SIZE) => {
            let this_id = ctx.this();
            let raf_id = buffer_field(ctx, this_id, "raf");

            if buffer_field(ctx, this_id, crate::vm::FIELD_CLOSED) != 0 || buffer_field(ctx, raf_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.nio.channels.ClosedChannelException".to_string()));
            }

            match ctx.vm.open_files.get(&raf_id) {
                Some(file) => match file.metadata() {
                    Ok(metadata) => Some(Ok(Some(metadata.len()))),
                    Err(e) => Some(Err(format!("java.io.IOException: {}", e))),
                },
                None => Some(Err("java.nio.channels.ClosedChannelException".to_string())),
            }
        }

        ("java/nio/channels/FileChannel", "read") | ("java/nio/channels/FileChannel", "write") => {
            if ctx.sig.is_some_and(|sig| sig.contains("[Ljava/nio/ByteBuffer;")) {
                return None;
            }

            let this_id = ctx.this();
            let buf_id = ctx.arg(1);
            if buf_id == 0 {
                return Some(Err(npe()));
            }

            let positional = ctx.shorty == "ILJ";
            let file_position = if positional {
                let requested = ctx.arg_u64(2) as i64;
                if requested < 0 {
                    return Some(Err("java.lang.IllegalArgumentException: Negative position".to_string()));
                }

                Some(requested as u64)
            } else {
                None
            };

            let state = match buf_state(ctx.vm, buf_id) {
                Some(state) => state,
                None => return Some(Err(npe())),
            };

            if ctx.method == "read" && state.readonly == 1 {
                return Some(Err("java.lang.IllegalArgumentException: Read-only buffer".to_string()));
            }

            let raf_id = buffer_field(ctx, this_id, "raf");
            if buffer_field(ctx, this_id, crate::vm::FIELD_CLOSED) != 0 || buffer_field(ctx, raf_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.nio.channels.ClosedChannelException".to_string()));
            }
            if ctx.method == "read" && !channel_flag(ctx, this_id, "readable", true) {
                return Some(Err("java.nio.channels.NonReadableChannelException".to_string()));
            }
            if ctx.method == "write" && !channel_flag(ctx, this_id, "writable", true) {
                return Some(Err("java.nio.channels.NonWritableChannelException".to_string()));
            }
            let append = ctx.method == "write" && channel_flag(ctx, this_id, "append", false);

            let channel_position = match ctx.vm.heap.get(raf_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_POS_HI).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            let position = if append {
                match ctx.vm.open_files.get(&raf_id) {
                    Some(file) => file.metadata().map(|m| m.len()).unwrap_or(channel_position),
                    None => channel_position,
                }
            } else {
                file_position.unwrap_or(channel_position)
            };
            let backing = match ctx.vm.heap.get(state.arr) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => return Some(Err(npe())),
            };

            let start = (state.offset as usize).saturating_add(state.position as usize);
            let remaining = (state.remaining() as usize).min(backing.saturating_sub(start));
            if remaining == 0 {
                return Some(Ok(Some(0)));
            }

            use std::io::{Read, Seek, Write};
            if ctx.method == "read" {
                let mut read_buf = vec![0u8; remaining];
                let count = match ctx.vm.open_files.get_mut(&raf_id) {
                    Some(file) => match file.seek(std::io::SeekFrom::Start(position)).and_then(|_| file.read(&mut read_buf)) {
                        Ok(count) => count,
                        Err(e) => return Some(Err(format!("java.io.IOException: {}", e))),
                    },
                    None => return Some(Err("java.nio.channels.ClosedChannelException".to_string())),
                };

                if count == 0 {
                    return Some(Ok(Some(0xffffffff)));
                }

                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(state.arr) {
                    for (i, &byte) in read_buf[..count].iter().enumerate() {
                        b[start + i] = byte as i8;
                    }
                }

                set_buf_position(ctx.vm, buf_id, state.position + count as u32);
                if !positional {
                    let new_position = channel_position + count as u64;
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(raf_id) {
                        fields.insert(crate::vm::FIELD_POS.to_string(), (new_position & 0xffffffff) as u32);
                        fields.insert(crate::vm::FIELD_POS_HI.to_string(), (new_position >> 32) as u32);
                    }
                }

                Some(Ok(Some(count as u64)))
            } else {
                let slice: Vec<u8> = match ctx.vm.heap.get(state.arr) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.get(start..start + remaining).unwrap_or(&[]).iter().map(|&x| x as u8).collect(),
                    _ => Vec::new(),
                };

                match ctx.vm.open_files.get_mut(&raf_id) {
                    Some(file) => match file.seek(std::io::SeekFrom::Start(position)).and_then(|_| file.write_all(&slice)) {
                        Ok(()) => {}
                        Err(e) => return Some(Err(format!("java.io.IOException: {}", e))),
                    },
                    None => return Some(Err("java.nio.channels.ClosedChannelException".to_string())),
                }

                set_buf_position(ctx.vm, buf_id, state.position + remaining as u32);
                if !positional || append {
                    let new_position = position + remaining as u64;
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(raf_id) {
                        fields.insert(crate::vm::FIELD_POS.to_string(), (new_position & 0xffffffff) as u32);
                        fields.insert(crate::vm::FIELD_POS_HI.to_string(), (new_position >> 32) as u32);
                    }
                }

                Some(Ok(Some(remaining as u64)))
            }
        }

        ("java/nio/channels/FileChannel", "open") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err(npe())),
            };
            let options = match option_names(ctx, 1) {
                Ok(options) => options,
                Err(e) => return Some(Err(e)),
            };
            let read = options.is_empty() || has_option(&options, "READ");
            let append = has_option(&options, "APPEND");
            let write = has_option(&options, "WRITE") || append;
            if read && append && has_option(&options, "READ") {
                return Some(Err("java.lang.IllegalArgumentException: READ + APPEND not allowed".to_string()));
            }
            if append && has_option(&options, "TRUNCATE_EXISTING") {
                return Some(Err("java.lang.IllegalArgumentException: APPEND + TRUNCATE_EXISTING not allowed".to_string()));
            }
            let create_new = has_option(&options, "CREATE_NEW");
            let create = create_new || has_option(&options, "CREATE");
            let truncate = has_option(&options, "TRUNCATE_EXISTING") && write;
            let opened = std::fs::OpenOptions::new()
                .read(read)
                .write(write && !append)
                .append(append)
                .create(create && !create_new)
                .create_new(create_new)
                .truncate(truncate)
                .open(effective_path(&p));
            let file = match opened {
                Ok(file) => file,
                Err(e) => return Some(Err(map_fs_error(&p, &e))),
            };
            if file.metadata().is_ok_and(|m| m.is_dir()) {
                return Some(Err(format!("java.nio.file.FileSystemException: {}: Is a directory", p)));
            }
            let path_str_id = ctx.vm.heap.alloc_string(&p);
            let mode_id = ctx.vm.heap.alloc_string(if write { "rw" } else { "r" });
            let mut raf_fields = crate::hash::InternalMap::default();
            raf_fields.insert(crate::vm::FIELD_PATH.to_string(), path_str_id);
            raf_fields.insert("mode".to_string(), mode_id);
            raf_fields.insert(crate::vm::FIELD_POS.to_string(), 0);
            raf_fields.insert(crate::vm::FIELD_POS_HI.to_string(), 0);
            raf_fields.insert(crate::vm::FIELD_CLOSED.to_string(), 0);
            let raf_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/RandomAccessFile;"),
                fields: raf_fields.into(),
            });
            ctx.vm.open_files.insert(raf_id, file);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("raf".to_string(), raf_id);
            fields.insert("readable".to_string(), if read { 1 } else { 0 });
            fields.insert("writable".to_string(), if write { 1 } else { 0 });
            fields.insert("append".to_string(), if append { 1 } else { 0 });
            fields.insert(crate::vm::FIELD_CLOSED.to_string(), 0);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/channels/FileChannel;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/channels/FileChannel", "truncate") => {
            let this_id = ctx.this();
            let size = ctx.arg_u64(1) as i64;
            if size < 0 {
                return Some(Err("java.lang.IllegalArgumentException: Negative size".to_string()));
            }
            let raf_id = buffer_field(ctx, this_id, "raf");
            if buffer_field(ctx, this_id, crate::vm::FIELD_CLOSED) != 0 || buffer_field(ctx, raf_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.nio.channels.ClosedChannelException".to_string()));
            }
            if !channel_flag(ctx, this_id, "writable", true) {
                return Some(Err("java.nio.channels.NonWritableChannelException".to_string()));
            }
            let current = match ctx.vm.open_files.get(&raf_id) {
                Some(file) => match file.metadata() {
                    Ok(m) => m.len(),
                    Err(e) => return Some(Err(format!("java.io.IOException: {}", e))),
                },
                None => return Some(Err("java.nio.channels.ClosedChannelException".to_string())),
            };
            if (size as u64) < current {
                match ctx.vm.open_files.get(&raf_id) {
                    Some(file) => {
                        if let Err(e) = file.set_len(size as u64) {
                            return Some(Err(format!("java.io.IOException: {}", e)));
                        }
                    }
                    None => return Some(Err("java.nio.channels.ClosedChannelException".to_string())),
                }
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(raf_id) {
                    let low = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_POS_HI).copied().unwrap_or(0) as u64;
                    if low | (high << 32) > size as u64 {
                        fields.insert(crate::vm::FIELD_POS.to_string(), (size as u64 & 0xffffffff) as u32);
                        fields.insert(crate::vm::FIELD_POS_HI.to_string(), (size as u64 >> 32) as u32);
                    }
                }
            }
            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/channels/FileChannel", "map") => {
            let this_id = ctx.this();
            let mode_id = ctx.arg(1);
            if mode_id == 0 {
                return Some(Err(npe()));
            }
            let mode_name = match ctx.vm.heap.get(mode_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields
                    .get(crate::vm::FIELD_NAME)
                    .and_then(|&name_id| ctx.vm.heap.get_string(name_id))
                    .map(|name| name.to_string())
                    .unwrap_or_default(),
                _ => String::new(),
            };
            let position = ctx.arg_u64(2) as i64;
            let size = ctx.arg_u64(4) as i64;
            if position < 0 {
                return Some(Err("java.lang.IllegalArgumentException: Negative position".to_string()));
            }
            if size < 0 {
                return Some(Err("java.lang.IllegalArgumentException: Negative size".to_string()));
            }
            if size > i32::MAX as i64 {
                return Some(Err("java.lang.IllegalArgumentException: Size exceeds Integer.MAX_VALUE".to_string()));
            }
            let raf_id = buffer_field(ctx, this_id, "raf");
            if buffer_field(ctx, this_id, crate::vm::FIELD_CLOSED) != 0 || buffer_field(ctx, raf_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.nio.channels.ClosedChannelException".to_string()));
            }
            let read_only = mode_name == "READ_ONLY";
            if read_only && !channel_flag(ctx, this_id, "readable", true) {
                return Some(Err("java.nio.channels.NonReadableChannelException".to_string()));
            }
            if !read_only && !channel_flag(ctx, this_id, "writable", true) {
                return Some(Err("java.nio.channels.NonWritableChannelException".to_string()));
            }
            let path = match ctx.vm.heap.get(raf_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields
                    .get(crate::vm::FIELD_PATH)
                    .and_then(|&pid| ctx.vm.heap.get_string(pid))
                    .map(|p| p.to_string())
                    .unwrap_or_default(),
                _ => String::new(),
            };
            let file_len = match ctx.vm.open_files.get(&raf_id) {
                Some(file) => match file.metadata() {
                    Ok(m) => m.len(),
                    Err(e) => return Some(Err(format!("java.io.IOException: {}", e))),
                },
                None => return Some(Err("java.nio.channels.ClosedChannelException".to_string())),
            };
            let end = position as u64 + size as u64;
            if end > file_len {
                if read_only {
                    return Some(Err("java.io.IOException: Channel not open for writing - cannot extend file to required size".to_string()));
                }
                match ctx.vm.open_files.get(&raf_id) {
                    Some(file) => {
                        if let Err(e) = file.set_len(end) {
                            return Some(Err(format!("java.io.IOException: {}", e)));
                        }
                    }
                    None => return Some(Err("java.nio.channels.ClosedChannelException".to_string())),
                }
            }
            if size > MAX_BUFFER_BYTES as i64 {
                return Some(Err("java.lang.OutOfMemoryError: capacity too large".to_string()));
            }
            let mut bytes = vec![0i8; size as usize];
            {
                use std::io::{Read, Seek};
                match ctx.vm.open_files.get_mut(&raf_id) {
                    Some(file) => {
                        let mut raw = vec![0u8; size as usize];
                        if file.seek(std::io::SeekFrom::Start(position as u64)).and_then(|_| file.read_exact(&mut raw)).is_ok() {
                            bytes = raw.into_iter().map(|b| b as i8).collect();
                        }
                    }
                    None => return Some(Err("java.nio.channels.ClosedChannelException".to_string())),
                }
            }
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(bytes),
            });
            let cap = size as u32;
            let state = BufState { arr: arr_id, offset: 0, position: 0, limit: cap, capacity: cap, le: 0, direct: 1, readonly: if read_only { 1 } else { 0 }, short_backed: 0, mark: 0 };
            let id = alloc_buffer(ctx.vm, "Ljava/nio/MappedByteBuffer;", state);
            let path_str_id = ctx.vm.heap.alloc_string(&path);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(id) {
                fields.insert("map_path".to_string(), path_str_id);
                fields.insert("map_offset".to_string(), (position as u64 & 0xffffffff) as u32);
                fields.insert("map_offset_hi".to_string(), (position as u64 >> 32) as u32);
                fields.insert("map_mode".to_string(), match mode_name.as_str() { "READ_WRITE" => 1, "PRIVATE" => 2, _ => 0 });
            }
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/channels/FileChannel", "force") => {
            let this_id = ctx.this();
            let raf_id = buffer_field(ctx, this_id, "raf");
            if buffer_field(ctx, this_id, crate::vm::FIELD_CLOSED) != 0 || buffer_field(ctx, raf_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.nio.channels.ClosedChannelException".to_string()));
            }
            match ctx.vm.open_files.get(&raf_id) {
                Some(file) => {
                    let result = if ctx.arg(1) != 0 { file.sync_all() } else { file.sync_data() };
                    match result {
                        Ok(()) => Some(ctx.ok_void()),
                        Err(e) => Some(Err(format!("java.io.IOException: {}", e))),
                    }
                }
                None => Some(Err("java.nio.channels.ClosedChannelException".to_string())),
            }
        }

        ("java/nio/channels/FileChannel" | "java/nio/channels/spi/AbstractInterruptibleChannel" | "java/nio/channels/Channel", "isOpen") => {
            let this_id = ctx.this();
            let raf_id = buffer_field(ctx, this_id, "raf");
            let open = buffer_field(ctx, this_id, crate::vm::FIELD_CLOSED) == 0
                && (raf_id == 0 || buffer_field(ctx, raf_id, crate::vm::FIELD_CLOSED) == 0);
            Some(Ok(Some(if open { 1 } else { 0 })))
        }

        ("java/nio/MappedByteBuffer", "force") => {
            let this_id = ctx.this();
            let state = match buf_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Err(npe())),
            };
            if buffer_field(ctx, this_id, "map_mode") == 1 {
                let path = match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields
                        .get("map_path")
                        .and_then(|&pid| ctx.vm.heap.get_string(pid))
                        .map(|p| p.to_string())
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                let offset = buffer_field(ctx, this_id, "map_offset") as u64
                    | ((buffer_field(ctx, this_id, "map_offset_hi") as u64) << 32);
                let bytes: Vec<u8> = match ctx.vm.heap.get(state.arr) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        let start = (state.offset as usize).min(b.len());
                        let end = (start + state.capacity as usize).min(b.len());
                        b[start..end].iter().map(|&x| x as u8).collect()
                    }
                    _ => Vec::new(),
                };
                use std::io::{Seek, Write};
                let opened = std::fs::OpenOptions::new().write(true).open(effective_path(&path));
                match opened {
                    Ok(mut file) => {
                        if let Err(e) = file.seek(std::io::SeekFrom::Start(offset)).and_then(|_| file.write_all(&bytes)).and_then(|_| file.sync_data()) {
                            return Some(Err(format!("java.io.IOException: {}", e)));
                        }
                    }
                    Err(e) => return Some(Err(map_fs_error(&path, &e))),
                }
            }
            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/MappedByteBuffer", "load") => Some(Ok(Some(ctx.this() as u64))),
        ("java/nio/MappedByteBuffer", "isLoaded") => Some(Ok(Some(1))),

        ("java/nio/channels/FileChannel", crate::vm::METHOD_CLOSE) => {
            let this_id = ctx.this();
            let raf_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("raf").copied().unwrap_or(0),
                _ => 0,
            };

            ctx.vm.open_files.remove(&raf_id);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_CLOSED.to_string(), 1);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(raf_id) {
                fields.insert(crate::vm::FIELD_CLOSED.to_string(), 1);
            }

            Some(Ok(None))
        }

        ("java/nio/file/Paths", crate::vm::METHOD_GET) | ("java/nio/file/Path", "of") => {
            let first_id = ctx.arg(0);
            if first_id == 0 {
                return Some(Err(npe()));
            }

            let is_uri = ctx.sig.is_some_and(|sig| sig.contains("Ljava/net/URI;")) || (ctx.vm.heap.get_string(first_id).is_none() && matches!(ctx.vm.heap.get(first_id), Some(DalvikObject::Instance { fields, .. }) if fields.get("string").is_some()));
            if is_uri {
                let uri = match ctx.vm.heap.get(first_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get("string").and_then(|&id| ctx.vm.heap.get_string(id)).map(|s| s.to_string()),
                    _ => None,
                };

                let uri = match uri {
                    Some(uri) => uri,
                    None => return Some(Err(npe())),
                };

                let path_str = match uri_to_path_str(&uri) {
                    Ok(path_str) => path_str,
                    Err(e) => return Some(Err(e)),
                };

                let id = alloc_path(ctx.vm, &path_str);
                return Some(Ok(Some(id as u64)));
            }

            let mut path_str = match ctx.vm.heap.get_string(first_id) {
                Some(first) => first.to_string(),
                None => return Some(Err(npe())),
            };

            if ctx.args.len() > 1 {
                let more_id = ctx.arg(1);
                if more_id == 0 {
                    return Some(Err(npe()));
                }

                if let Some(DalvikObject::Array { data: ArrayData::Object(parts), .. }) = ctx.vm.heap.get(more_id) {
                    let parts = parts.clone();
                    for part_id in parts {
                        if part_id == 0 {
                            return Some(Err(npe()));
                        }

                        let part = match ctx.vm.heap.get_string(part_id) {
                            Some(part) => part.to_string(),
                            None => return Some(Err(npe())),
                        };

                        if part.is_empty() {
                            continue;
                        }

                        if !path_str.is_empty() && !path_str.ends_with('/') {
                            path_str.push('/');
                        }

                        path_str.push_str(&part);
                    }
                }
            }

            let id = alloc_path(ctx.vm, &path_str);
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/ByteOrder", "nativeOrder") => {
            let ord_field = if cfg!(target_endian = "little") { "LITTLE_ENDIAN" } else { "BIG_ENDIAN" };
            Some(Ok(Some(ctx.vm.get_static_field("Ljava/nio/ByteOrder;", ord_field))))
        }

        ("java/nio/ByteOrder", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let name = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields
                    .get(crate::vm::FIELD_NAME)
                    .and_then(|&name_id| ctx.vm.heap.get_string(name_id))
                    .map(|name| name.to_string())
                    .unwrap_or_else(|| if fields.get(crate::vm::FIELD_ORDINAL).copied().unwrap_or(0) == 1 { "LITTLE_ENDIAN".to_string() } else { "BIG_ENDIAN".to_string() }),
                _ => "BIG_ENDIAN".to_string(),
            };

            let id = ctx.vm.heap.alloc_string(&name);
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Path", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let id = ctx.vm.heap.alloc_string(&p);

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Path", "toFile") => {
            let this_id = ctx.this();
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let path_id = ctx.vm.heap.alloc_string(&p);
            let mut fields = crate::hash::InternalMap::default();

            fields.insert(crate::vm::FIELD_PATH.to_string(), path_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/File;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Path", "toAbsolutePath") => {
            let this_id = ctx.this();
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let absolute = match absolutize_path_str(&p) {
                Ok(absolute) => absolute,
                Err(e) => return Some(Err(e)),
            };

            if absolute == p {
                return Some(Ok(Some(this_id as u64)));
            }

            let id = alloc_path(ctx.vm, &absolute);
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Path", "normalize") => {
            let this_id = ctx.this();
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let normalized = normalize_path_str(&p);
            if normalized == p {
                return Some(Ok(Some(this_id as u64)));
            }

            let id = alloc_path(ctx.vm, &normalized);
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Path", "toRealPath") => {
            let this_id = ctx.this();
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let options = match option_names(ctx, 1) {
                Ok(options) => options,
                Err(e) => return Some(Err(e)),
            };

            let absolute = match absolutize_path_str(&p) {
                Ok(absolute) => absolute,
                Err(e) => return Some(Err(e)),
            };

            if has_option(&options, "NOFOLLOW_LINKS") {
                if let Err(e) = std::fs::symlink_metadata(effective_path(&absolute)) {
                    return Some(Err(map_fs_error(&p, &e)));
                }

                let real = match parent_path_str(&absolute) {
                    Some(parent) => match std::fs::canonicalize(&parent) {
                        Ok(parent) => {
                            let parent = guest_host_path(&parent.to_string_lossy());
                            match file_name_str(&absolute) {
                                Some(name) if !name.is_empty() => {
                                    if parent.ends_with('/') { format!("{}{}", parent, name) } else { format!("{}/{}", parent, name) }
                                }
                                _ => parent,
                            }
                        }
                        Err(e) => return Some(Err(map_fs_error(&p, &e))),
                    },
                    None => normalize_path_str(&absolute),
                };

                let id = alloc_path(ctx.vm, &real);
                return Some(Ok(Some(id as u64)));
            }

            match std::fs::canonicalize(effective_path(&absolute)) {
                Ok(real) => {
                    let id = alloc_path(ctx.vm, &guest_host_path(&real.to_string_lossy()));
                    Some(Ok(Some(id as u64)))
                }
                Err(e) => Some(Err(map_fs_error(&p, &e))),
            }
        }

        ("java/nio/file/Path", "getFileName") => {
            let this_id = ctx.this();
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            match file_name_str(&p) {
                Some(name) => {
                    let id = alloc_path(ctx.vm, &name);
                    Some(Ok(Some(id as u64)))
                }
                None => Some(Ok(Some(0))),
            }
        }

        ("java/nio/file/Path", "getParent") => {
            let this_id = ctx.this();
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            match parent_path_str(&p) {
                Some(parent) => {
                    let id = alloc_path(ctx.vm, &parent);
                    Some(Ok(Some(id as u64)))
                }
                None => Some(Ok(Some(0))),
            }
        }

        ("java/nio/file/Path", "getNameCount") => {
            let this_id = ctx.this();
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            Some(Ok(Some(path_elements(&p).len() as u64)))
        }

        ("java/nio/file/Path", "getName") => {
            let this_id = ctx.this();
            let idx = ctx.arg_i32(1);
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let elems = path_elements(&p);

            if idx < 0 || idx as usize >= elems.len() {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            let id = alloc_path(ctx.vm, &elems[idx as usize]);
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Path", "startsWith") | ("java/nio/file/Path", "endsWith") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if other_id == 0 {
                return Some(Err(npe()));
            }

            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let other = ctx.vm.heap.get_string(other_id).map(|s| s.to_string()).or_else(|| get_file_path(ctx.vm, other_id)).unwrap_or_default();
            let mine = path_elements(&p);
            let theirs = path_elements(&other);
            let mine_rooted = p.starts_with('/');
            let other_rooted = other.starts_with('/');
            let result = if ctx.method == "startsWith" {
                mine_rooted == other_rooted && theirs.len() <= mine.len() && mine[..theirs.len()] == theirs[..]
            } else if other_rooted {
                mine_rooted && mine == theirs
            } else {
                theirs.len() <= mine.len() && mine[mine.len() - theirs.len()..] == theirs[..]
            };

            Some(Ok(Some(if result { 1 } else { 0 })))
        }

        ("java/nio/file/Path", "resolve") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if other_id == 0 {
                return Some(Err(npe()));
            }

            let base = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let other = ctx.vm.heap.get_string(other_id).map(|s| s.to_string()).or_else(|| get_file_path(ctx.vm, other_id)).unwrap_or_default();
            let resolved = if other.is_empty() {
                base.clone()
            } else if other.starts_with('/') || base.is_empty() {
                other.clone()
            } else if base.ends_with('/') {
                format!("{}{}", base, other)
            } else {
                format!("{}/{}", base, other)
            };

            if resolved == base {
                return Some(Ok(Some(this_id as u64)));
            }

            let id = alloc_path(ctx.vm, &resolved);
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Path", "relativize") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if other_id == 0 {
                return Some(Err(npe()));
            }
            let base = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let other = match get_file_path(ctx.vm, other_id) {
                Some(other) => other,
                None => return Some(Err(npe())),
            };
            if base.starts_with('/') != other.starts_with('/') {
                return Some(Err("java.lang.IllegalArgumentException: 'other' is different type of Path".to_string()));
            }
            let base_elems = path_elements(&base);
            let other_elems = path_elements(&other);
            let base_elems: Vec<&String> = base_elems.iter().filter(|e| !e.is_empty()).collect();
            let other_elems: Vec<&String> = other_elems.iter().filter(|e| !e.is_empty()).collect();
            let mut common = 0;
            while common < base_elems.len() && common < other_elems.len() && base_elems[common] == other_elems[common] {
                common += 1;
            }
            let mut parts: Vec<String> = Vec::new();
            for _ in common..base_elems.len() {
                parts.push("..".to_string());
            }
            for elem in &other_elems[common..] {
                parts.push((*elem).clone());
            }
            let id = alloc_path(ctx.vm, &parts.join("/"));
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Files", "exists")
        | ("java/nio/file/Files", "notExists")
        | ("java/nio/file/Files", "isRegularFile")
        | ("java/nio/file/Files", "isDirectory")
        | ("java/nio/file/Files", "isSymbolicLink") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err(npe())),
            };

            let options = match option_names(ctx, 1) {
                Ok(options) => options,
                Err(e) => return Some(Err(e)),
            };

            let nofollow = has_option(&options, "NOFOLLOW_LINKS");
            let metadata = if nofollow || ctx.method == "isSymbolicLink" {
                std::fs::symlink_metadata(effective_path(&p))
            } else {
                std::fs::metadata(effective_path(&p))
            };

            let result = match ctx.method {
                "exists" => metadata.is_ok(),
                "notExists" => metadata.is_err(),
                "isRegularFile" => metadata.is_ok_and(|m| m.is_file()),
                "isDirectory" => metadata.is_ok_and(|m| m.is_dir()),
                _ => metadata.is_ok_and(|m| m.file_type().is_symlink()),
            };

            Some(Ok(Some(if result { 1 } else { 0 })))
        }

        ("java/nio/file/Files", crate::vm::METHOD_SIZE) => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err(npe())),
            };

            match std::fs::metadata(effective_path(&p)) {
                Ok(m) => Some(Ok(Some(m.len()))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Err(format!("java.nio.file.NoSuchFileException: {}", p))),
                Err(e) => Some(Err(format!("java.io.IOException: {}: {}", p, e))),
            }
        }

        ("java/nio/file/Files", "readAllBytes") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err(npe())),
            };

            let bytes = match read_file_capped(effective_path(&p)) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&bytes)),
            });

            Some(Ok(Some(arr_id as u64)))
        }

        ("java/nio/file/Files", "newInputStream") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err(npe())),
            };

            let bytes = match read_file_capped(effective_path(&p)) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&bytes)),
            });

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_BUF.to_string(), arr_id);
            fields.insert(crate::vm::FIELD_POS.to_string(), 0);
            fields.insert(crate::vm::FIELD_COUNT.to_string(), bytes.len() as u32);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/ByteArrayInputStream;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Files", "newBufferedWriter") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err(npe())),
            };

            let has_charset = ctx.sig_has_param("Ljava/nio/charset/Charset;");
            if has_charset && ctx.arg(1) == 0 {
                return Some(Err(npe()));
            }

            let charset_name = if has_charset { charset_name_of(ctx.vm, ctx.arg(1)) } else { "UTF-8".to_string() };
            let options = match option_names(ctx, if has_charset { 2 } else { 1 }) {
                Ok(options) => options,
                Err(e) => return Some(Err(e)),
            };

            if has_option(&options, "READ") {
                return Some(Err("java.lang.IllegalArgumentException: READ not allowed".to_string()));
            }

            let append = has_option(&options, "APPEND");
            let create_new = has_option(&options, "CREATE_NEW");
            let create = options.is_empty() || has_option(&options, "CREATE");
            let truncate = (options.is_empty() || has_option(&options, "TRUNCATE_EXISTING")) && !append && !create_new;
            let opened = std::fs::OpenOptions::new()
                .write(true)
                .append(append)
                .create(create && !create_new)
                .create_new(create_new)
                .truncate(truncate)
                .open(effective_path(&p));

            if let Err(e) = opened {
                return Some(Err(format!("java.io.IOException: {}: {}", p, e)));
            }

            let path_str_id = ctx.vm.heap.alloc_string(&p);
            let charset_id = ctx.vm.heap.alloc_string(&charset_name);
            let mut writer_fields = crate::hash::InternalMap::default();
            writer_fields.insert(crate::vm::FIELD_PATH.to_string(), path_str_id);
            writer_fields.insert(crate::vm::FIELD_CHARSET.to_string(), charset_id);
            let writer_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/FileWriter;"),
                fields: writer_fields.into(),
            });

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_OUT.to_string(), writer_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/BufferedWriter;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Files", "newBufferedReader") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err(npe())),
            };

            let has_charset = ctx.sig_has_param("Ljava/nio/charset/Charset;");
            if has_charset && ctx.arg(1) == 0 {
                return Some(Err(npe()));
            }

            let charset_name = if has_charset { charset_name_of(ctx.vm, ctx.arg(1)) } else { "UTF-8".to_string() };
            let bytes = match read_file_capped(effective_path(&p)) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };

            let text = match decode_bytes(&bytes, &charset_name) {
                Ok(text) => text,
                Err(e) => return Some(Err(e)),
            };

            let text_id = ctx.vm.heap.alloc_string(&text);
            let mut reader_fields = crate::hash::InternalMap::default();
            reader_fields.insert("str".to_string(), text_id);
            reader_fields.insert(crate::vm::FIELD_POS.to_string(), 0);
            reader_fields.insert(crate::vm::FIELD_CLOSED.to_string(), 0);
            let reader_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/StringReader;"),
                fields: reader_fields.into(),
            });

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_IN.to_string(), reader_id);
            fields.insert(crate::vm::FIELD_POS.to_string(), 0);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/BufferedReader;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Files", "readAllLines") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err(npe())),
            };

            if ctx.args.len() > 1 && ctx.arg(1) == 0 {
                return Some(Err(npe()));
            }

            let bytes = match read_file_capped(effective_path(&p)) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };

            let charset_name = if ctx.args.len() > 1 {
                if ctx.arg(1) == 0 {
                    return Some(Err(npe()));
                }

                charset_name_of(ctx.vm, ctx.arg(1))
            } else {
                "UTF-8".to_string()
            };

            let text = match decode_bytes(&bytes, &charset_name) {
                Ok(text) => text,
                Err(e) => return Some(Err(e)),
            };
            let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
            let mut lines: Vec<&str> = normalized.split('\n').collect();

            if normalized.is_empty() || normalized.ends_with('\n') {
                lines.pop();
            }

            let mut fields = crate::vm::InstanceFields::default();
            for (i, line) in lines.iter().enumerate() {
                let line_id = ctx.vm.heap.alloc_string(line);
                fields.set_elem(i, line_id);
            }

            fields.set_coll_len((lines.len() as u32) as usize);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields,
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Files", "readString") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err(npe())),
            };

            let charset_name = if ctx.args.len() > 1 {
                if ctx.arg(1) == 0 {
                    return Some(Err(npe()));
                }

                charset_name_of(ctx.vm, ctx.arg(1))
            } else {
                "UTF-8".to_string()
            };

            let bytes = match read_file_capped(effective_path(&p)) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };

            let text = match decode_bytes(&bytes, &charset_name) {
                Ok(text) => text,
                Err(e) => return Some(Err(e)),
            };

            let id = ctx.vm.heap.alloc_string(&text);
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Files", "writeString") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err(npe())),
            };

            let text = match ctx.vm.heap.get_string(ctx.arg(1)) {
                Some(text) => text.to_string(),
                None => return Some(Err(npe())),
            };

            let has_charset = ctx.sig_has_param("Ljava/nio/charset/Charset;");
            let charset_name = if has_charset {
                if ctx.arg(2) == 0 {
                    return Some(Err(npe()));
                }

                charset_name_of(ctx.vm, ctx.arg(2))
            } else {
                "UTF-8".to_string()
            };

            let options_index = if has_charset { 3 } else { 2 };
            let options = match option_names(ctx, options_index) {
                Ok(options) => options,
                Err(e) => return Some(Err(e)),
            };

            if has_option(&options, "READ") {
                return Some(Err("java.lang.IllegalArgumentException: READ not allowed".to_string()));
            }

            let bytes = match encode_text(&text, &charset_name) {
                Ok(bytes) => bytes,
                Err(e) => return Some(Err(e)),
            };

            let append = has_option(&options, "APPEND");
            let create_new = has_option(&options, "CREATE_NEW");
            let create = options.is_empty() || has_option(&options, "CREATE");
            let truncate = (options.is_empty() || has_option(&options, "TRUNCATE_EXISTING")) && !append && !create_new;
            let opened = std::fs::OpenOptions::new()
                .write(true)
                .append(append)
                .create(create && !create_new)
                .create_new(create_new)
                .truncate(truncate)
                .open(effective_path(&p));

            let mut file = match opened {
                Ok(file) => file,
                Err(e) => return Some(Err(map_fs_error(&p, &e))),
            };

            use std::io::Write as _;
            if let Err(e) = file.write_all(&bytes) {
                return Some(Err(map_fs_error(&p, &e)));
            }

            Some(Ok(Some(path_id as u64)))
        }

        ("java/nio/file/Files", "lines") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err(npe())),
            };

            let charset_name = if ctx.args.len() > 1 {
                if ctx.arg(1) == 0 {
                    return Some(Err(npe()));
                }

                charset_name_of(ctx.vm, ctx.arg(1))
            } else {
                "UTF-8".to_string()
            };

            let bytes = match read_file_capped(effective_path(&p)) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };

            let text = match decode_bytes(&bytes, &charset_name) {
                Ok(text) => text,
                Err(e) => return Some(Err(e)),
            };

            let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
            let mut lines: Vec<&str> = normalized.split('\n').collect();
            if normalized.is_empty() || normalized.ends_with('\n') {
                lines.pop();
            }

            let elems = lines.iter().map(|line| ctx.vm.heap.alloc_string(line)).collect();
            let id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::Stream(crate::vm::StreamData::objects(elems))));
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Files", "write") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err(npe())),
            };

            let iterable = ctx.sig_has_param("Ljava/lang/Iterable;");
            let options_index = if ctx.sig_has_param("Ljava/nio/charset/Charset;") { 3 } else { 2 };
            let options = match option_names(ctx, options_index) {
                Ok(options) => options,
                Err(e) => return Some(Err(e)),
            };

            if has_option(&options, "READ") {
                return Some(Err("java.lang.IllegalArgumentException: READ not allowed".to_string()));
            }

            let data: Vec<u8> = if iterable {
                let iterable_id = ctx.arg(1);
                if iterable_id == 0 {
                    return Some(Err(npe()));
                }

                let elems = iterable_elements(ctx.vm, iterable_id);
                if elems.contains(&0) {
                    return Some(Err(npe()));
                }

                let charset_name = if ctx.sig_has_param("Ljava/nio/charset/Charset;") {
                    if ctx.arg(2) == 0 {
                        return Some(Err(npe()));
                    }

                    charset_name_of(ctx.vm, ctx.arg(2))
                } else {
                    "UTF-8".to_string()
                };

                let mut text = String::new();
                for &eid in &elems {
                    text.push_str(&element_text(ctx.vm, eid));
                    text.push('\n');
                }

                match encode_text(&text, &charset_name) {
                    Ok(data) => data,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                let bytes_id = ctx.arg(1);
                if bytes_id == 0 {
                    return Some(Err(npe()));
                }

                match ctx.vm.heap.get(bytes_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => bytes.iter().map(|&b| b as u8).collect(),
                    Some(DalvikObject::Array { data: ArrayData::Int(ints), .. }) => ints.iter().map(|&i| i as u8).collect(),
                    _ => return Some(Err(npe())),
                }
            };

            let append = has_option(&options, "APPEND");
            let create_new = has_option(&options, "CREATE_NEW");
            let create = options.is_empty() || has_option(&options, "CREATE");
            let truncate = (options.is_empty() || has_option(&options, "TRUNCATE_EXISTING")) && !append && !create_new;
            let opened = std::fs::OpenOptions::new()
                .write(true)
                .append(append)
                .create(create && !create_new)
                .create_new(create_new)
                .truncate(truncate)
                .open(effective_path(&p));

            let mut file = match opened {
                Ok(file) => file,
                Err(e) => return Some(Err(map_fs_error(&p, &e))),
            };

            use std::io::Write as _;
            if let Err(e) = file.write_all(&data) {
                return Some(Err(map_fs_error(&p, &e)));
            }

            Some(Ok(Some(path_id as u64)))
        }

        ("java/nio/file/Files", "createTempDirectory") | ("java/nio/file/Files", "createTempFile") => {
            let in_dir = ctx.sig.is_some_and(|sig| sig.starts_with("(Ljava/nio/file/Path;"));
            let mut index = 0usize;
            let dir = if in_dir {
                let dir_id = ctx.arg(0);
                index = 1;
                match get_file_path(ctx.vm, dir_id) {
                    Some(dir) => Some(dir),
                    None => return Some(Err(npe())),
                }
            } else {
                None
            };
            let prefix = if ctx.arg(index) == 0 {
                String::new()
            } else {
                match ctx.vm.heap.get_string(ctx.arg(index)) {
                    Some(prefix) => prefix.to_string(),
                    None => return Some(Err(npe())),
                }
            };
            let is_dir = ctx.method == "createTempDirectory";
            let suffix = if is_dir {
                String::new()
            } else if ctx.arg(index + 1) == 0 {
                ".tmp".to_string()
            } else {
                match ctx.vm.heap.get_string(ctx.arg(index + 1)) {
                    Some(suffix) => suffix.to_string(),
                    None => return Some(Err(npe())),
                }
            };
            match create_temp(dir, &prefix, &suffix, is_dir) {
                Ok(path) => {
                    let id = alloc_path(ctx.vm, &path);
                    Some(Ok(Some(id as u64)))
                }
                Err(e) => Some(Err(e)),
            }
        }

        ("java/nio/file/Files", "newDirectoryStream") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) if p.is_empty() => ".".to_string(),
                Some(p) => p,
                None => return Some(Err(npe())),
            };
            let glob = if ctx.sig.is_some_and(|sig| sig.contains("Ljava/lang/String;")) {
                if ctx.arg(1) == 0 {
                    return Some(Err(npe()));
                }
                match ctx.vm.heap.get_string(ctx.arg(1)) {
                    Some(glob) => Some(glob.to_string()),
                    None => return Some(Err(npe())),
                }
            } else {
                None
            };
            let filter_id = if ctx.sig.is_some_and(|sig| sig.contains("DirectoryStream$Filter")) { ctx.arg(1) } else { 0 };
            let entries = match std::fs::read_dir(effective_path(&p)) {
                Ok(entries) => entries,
                Err(e) => return Some(Err(map_fs_error(&p, &e))),
            };
            let mut entry_paths = Vec::new();
            for entry in entries {
                match entry {
                    Ok(entry) => {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if glob.as_ref().is_none_or(|glob| glob_matches(glob, &name)) {
                            entry_paths.push(join_guest_path(&p, &name));
                        }
                    }
                    Err(e) => return Some(Err(map_fs_error(&p, &e))),
                }
            }
            entry_paths.sort();
            let mut fields = crate::vm::InstanceFields::default();
            let mut count = 0usize;
            for ep in entry_paths {
                let entry_id = alloc_path(ctx.vm, &ep);
                if filter_id != 0 {
                    match crate::interp::invoke_instance_method(ctx.vm, filter_id, "accept", &[entry_id]) {
                        Ok(accepted) if accepted != 0 => {}
                        Ok(_) => continue,
                        Err(e) => return Some(Err(e)),
                    }
                }
                fields.set_elem(count, entry_id);
                count += 1;
            }
            fields.set_coll_len(count);
            fields.insert(crate::vm::FIELD_CLOSED.to_string(), 0);
            fields.insert("iterator_taken".to_string(), 0);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/file/DirectoryStream;"),
                fields,
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/DirectoryStream", "iterator") => {
            let this_id = ctx.this();
            if buffer_field(ctx, this_id, crate::vm::FIELD_CLOSED) != 0
                || buffer_field(ctx, this_id, "iterator_taken") != 0 {
                return Some(Err("java.lang.IllegalStateException: Iterator already obtained".to_string()));
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("iterator_taken".to_string(), 1);
            }
            let id = ctx.vm.heap.alloc_with_class_id(DalvikObject::Instance {
                class_name: crate::vm::iterator_class_name(),
                fields: crate::vm::InstanceFields::iterator(this_id, 0, 0, false),
            }, crate::vm::iterator_class_id());
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/DirectoryStream", crate::vm::METHOD_CLOSE) => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_CLOSED.to_string(), 1);
            }
            Some(ctx.ok_void())
        }

        ("java/nio/file/Files", "list") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) if p.is_empty() => ".".to_string(),
                Some(p) => p,
                None => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let entries = match std::fs::read_dir(&p) {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Err(format!("java.nio.file.NoSuchFileException: {}", p))),
                Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => return Some(Err(format!("java.nio.file.NotDirectoryException: {}", p))),
                Err(e) => return Some(Err(format!("java.io.IOException: {}: {}", p, e))),
            };

            let mut entry_paths = Vec::new();
            for entry in entries {
                match entry {
                    Ok(entry) => entry_paths.push(join_guest_path(&p, &entry.file_name().to_string_lossy())),
                    Err(e) => return Some(Err(format!("java.io.IOException: {}: {}", p, e))),
                }
            }

            entry_paths.sort();
            let mut paths = Vec::new();

            for ep in entry_paths {
                let str_id = ctx.vm.heap.alloc_string(&ep);
                let mut fields = crate::hash::InternalMap::default();
                fields.insert(crate::vm::FIELD_PATH.to_string(), str_id);

                let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/nio/file/Path;"),
                    fields: fields.into(),
                });

                paths.push(id);
            }

            let stream_id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::Stream(crate::vm::StreamData::objects(paths))));
            Some(Ok(Some(stream_id as u64)))
        }

        ("java/nio/file/Files", "createDirectories") | ("java/nio/file/Files", "createDirectory") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let path = Path::new(&p);
            if ctx.method == "createDirectories" && path.is_dir() {
                return Some(Ok(Some(path_id as u64)));
            }

            if path.exists() {
                return Some(Err(format!("java.nio.file.FileAlreadyExistsException: {}", p)));
            }

            let result = if ctx.method == "createDirectories" { std::fs::create_dir_all(path) } else { std::fs::create_dir(path) };
            match result {
                Ok(()) if path.is_dir() => Some(Ok(Some(path_id as u64))),
                Ok(()) => Some(Err(format!("java.io.IOException: {}", p))),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && path.is_dir() && ctx.method == "createDirectories" => Some(Ok(Some(path_id as u64))),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Some(Err(format!("java.nio.file.FileAlreadyExistsException: {}", p))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Err(format!("java.nio.file.NoSuchFileException: {}", p))),
                Err(e) => Some(Err(format!("java.io.IOException: {}: {}", p, e))),
            }
        }

        ("java/nio/file/Files", "newOutputStream") => {
            let path_id = ctx.arg(0);
            let path_str = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let append = option_named(ctx, "APPEND");
            let create_new = option_named(ctx, "CREATE_NEW");
            let opened = std::fs::OpenOptions::new().write(true).create(!create_new).create_new(create_new).append(append).truncate(!append && !create_new).open(&path_str);
            match opened {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Err(format!("java.nio.file.NoSuchFileException: {}", path_str))),
                Err(e) if e.kind() == std::io::ErrorKind::IsADirectory => return Some(Err(format!("java.nio.file.FileSystemException: {}: Is a directory", path_str))),
                Err(e) => return Some(Err(format!("java.io.IOException: {}: {}", path_str, e))),
            }

            let str_id = ctx.vm.heap.alloc_string(&path_str);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_PATH.to_string(), str_id);
            fields.insert("append".to_string(), if append { 1 } else { 0 });
            fields.insert(crate::vm::FIELD_CLOSED.to_string(), 0);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/FileOutputStream;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Files", "delete") | ("java/nio/file/Files", "deleteIfExists") => {
            let path_id = ctx.arg(0);
            let p = match get_file_path(ctx.vm, path_id) {
                Some(p) => p,
                None => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let path = Path::new(&p);
            if !path.exists() && std::fs::symlink_metadata(path).is_err() {
                if ctx.method == "deleteIfExists" {
                    return Some(Ok(Some(0)));
                }

                return Some(Err(format!("java.nio.file.NoSuchFileException: {}", p)));
            }

            let result = if path.is_dir() && !path.is_symlink() {
                std::fs::remove_dir(path)
            } else {
                std::fs::remove_file(path)
            };

            match result {
                Ok(()) => {
                    if ctx.method == "deleteIfExists" {
                        Some(Ok(Some(1)))
                    } else {
                        Some(ctx.ok_void())
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => {
                    Some(Err(format!("java.nio.file.DirectoryNotEmptyException: {}", p)))
                }
                Err(e) => Some(Err(format!("java.io.IOException: {}: {}", p, e))),
            }
        }

        ("java/nio/file/Files", "copy") | ("java/nio/file/Files", "move") => {
            if ctx.sig.is_some_and(|sig| sig.contains("Ljava/io/InputStream;") || sig.contains("Ljava/io/OutputStream;")) {
                return None;
            }

            let src_id = ctx.arg(0);
            let dst_id = ctx.arg(1);
            let src = match get_file_path(ctx.vm, src_id) {
                Some(p) => p,
                None => return Some(Err(npe())),
            };

            let dst = match get_file_path(ctx.vm, dst_id) {
                Some(p) => p,
                None => return Some(Err(npe())),
            };

            let options = match option_names(ctx, 2) {
                Ok(options) => options,
                Err(e) => return Some(Err(e)),
            };

            if src == dst {
                return Some(Ok(Some(dst_id as u64)));
            }

            let replace = has_option(&options, "REPLACE_EXISTING");
            let nofollow = ctx.method == "copy" && has_option(&options, "NOFOLLOW_LINKS");
            let src_link = match std::fs::symlink_metadata(effective_path(&src)) {
                Ok(metadata) => metadata,
                Err(e) => return Some(Err(map_fs_error(&src, &e))),
            };

            let src_followed = std::fs::metadata(effective_path(&src));
            if ctx.method == "copy" && !nofollow
                && let Err(e) = &src_followed {
                return Some(Err(map_fs_error(&src, e)));
            }

            let same_file = {
                let src_real = std::fs::canonicalize(effective_path(&src)).ok();
                let dst_real = std::fs::canonicalize(effective_path(&dst)).ok();
                match (src_real, dst_real) {
                    (Some(a), Some(b)) => a == b,
                    _ => {
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::MetadataExt as _;
                            match std::fs::symlink_metadata(effective_path(&dst)) {
                                Ok(dst_link) => src_link.dev() == dst_link.dev() && src_link.ino() == dst_link.ino(),
                                Err(_) => false,
                            }
                        }
                        #[cfg(not(unix))]
                        {
                            false
                        }
                    }
                }
            };

            if same_file {
                return Some(Ok(Some(dst_id as u64)));
            }

            let dst_link = std::fs::symlink_metadata(effective_path(&dst)).ok();
            if dst_link.is_some() && !replace {
                return Some(Err(format!("java.nio.file.FileAlreadyExistsException: {}", dst)));
            }

            let remove_dst = |dst: &str| -> Result<(), String> {
                let metadata = match std::fs::symlink_metadata(effective_path(dst)) {
                    Ok(metadata) => metadata,
                    Err(_) => return Ok(()),
                };

                let result = if metadata.is_dir() {
                    std::fs::remove_dir(effective_path(dst))
                } else {
                    std::fs::remove_file(effective_path(dst))
                };

                result.map_err(|e| map_fs_error(dst, &e))
            };

            if ctx.method == "move" {
                if dst_link.is_some()
                    && let Err(e) = remove_dst(&dst) {
                    return Some(Err(e));
                }

                return match std::fs::rename(effective_path(&src), effective_path(&dst)) {
                    Ok(()) => Some(Ok(Some(dst_id as u64))),
                    Err(e) => Some(Err(map_fs_error(&dst, &e))),
                };
            }

            if nofollow && src_link.file_type().is_symlink() {
                let target = match std::fs::read_link(effective_path(&src)) {
                    Ok(target) => target,
                    Err(e) => return Some(Err(map_fs_error(&src, &e))),
                };

                if dst_link.is_some()
                    && let Err(e) = remove_dst(&dst) {
                    return Some(Err(e));
                }

                #[cfg(unix)]
                let link_result = std::os::unix::fs::symlink(&target, effective_path(&dst));
                #[cfg(windows)]
                let link_result = if std::fs::metadata(effective_path(&src)).is_ok_and(|m| m.is_dir()) {
                    std::os::windows::fs::symlink_dir(&target, effective_path(&dst))
                } else {
                    std::os::windows::fs::symlink_file(&target, effective_path(&dst))
                };
                return match link_result {
                    Ok(()) => Some(Ok(Some(dst_id as u64))),
                    Err(e) => Some(Err(map_fs_error(&dst, &e))),
                };
            }

            let src_is_dir = src_followed.as_ref().is_ok_and(|m| m.is_dir());
            if src_is_dir {
                if let Some(metadata) = &dst_link {
                    if metadata.is_dir() {
                        let empty = std::fs::read_dir(effective_path(&dst)).is_ok_and(|mut entries| entries.next().is_none());
                        if empty {
                            return Some(Ok(Some(dst_id as u64)));
                        }

                        return Some(Err(format!("java.nio.file.DirectoryNotEmptyException: {}", dst)));
                    }

                    if let Err(e) = remove_dst(&dst) {
                        return Some(Err(e));
                    }
                }

                return match std::fs::create_dir(effective_path(&dst)) {
                    Ok(()) => Some(Ok(Some(dst_id as u64))),
                    Err(e) => Some(Err(map_fs_error(&dst, &e))),
                };
            }

            if dst_link.is_some()
                && let Err(e) = remove_dst(&dst) {
                return Some(Err(e));
            }

            match std::fs::copy(effective_path(&src), effective_path(&dst)) {
                Ok(_) => Some(Ok(Some(dst_id as u64))),
                Err(e) => Some(Err(map_fs_error(&dst, &e))),
            }
        }

        ("java/nio/file/FileSystemException", "<init>")
        | ("java/nio/file/NoSuchFileException", "<init>") => {
            let this_id = ctx.this();
            let file_id = ctx.arg(1);
            let other_id = if ctx.args.len() > 2 { ctx.arg(2) } else { 0 };
            let reason_id = if ctx.args.len() > 3 { ctx.arg(3) } else { 0 };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("file".to_string(), file_id);
                fields.insert("otherFile".to_string(), other_id);
                fields.insert("reason".to_string(), reason_id);
            }

            Some(Ok(None))
        }

        ("java/nio/file/FileSystemException", "getFile") => {
            let this_id = ctx.this();
            let file_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
            {
                fields.get("file").copied().unwrap_or(0)
            } else {
                0
            };

            Some(Ok(Some(file_id as u64)))
        }

        ("java/nio/file/FileSystemException", "getOtherFile") => {
            let this_id = ctx.this();
            let other_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("otherFile").copied().unwrap_or(0)
            } else {
                0
            };
            Some(Ok(Some(other_id as u64)))
        }

        ("java/nio/file/FileSystemException", "getReason") => {
            let this_id = ctx.this();
            let reason_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("reason").copied().unwrap_or(0)
            } else {
                0
            };
            Some(Ok(Some(reason_id as u64)))
        }

        ("java/nio/file/FileSystemException", "getMessage") => {
            let this_id = ctx.this();
            let (file, other, reason) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (
                    fields.get("file").and_then(|&id| ctx.vm.heap.get_string(id)).map(|s| s.to_string()),
                    fields.get("otherFile").and_then(|&id| ctx.vm.heap.get_string(id)).map(|s| s.to_string()),
                    fields.get("reason").and_then(|&id| ctx.vm.heap.get_string(id)).map(|s| s.to_string()),
                )
            } else {
                (None, None, None)
            };
            let detail = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields
                    .get(crate::vm::FIELD_DETAIL_MESSAGE)
                    .or_else(|| fields.get("message"))
                    .and_then(|&id| ctx.vm.heap.get_string(id))
                    .map(|s| s.to_string()),
                _ => None,
            };
            if file.is_none() && other.is_none() && reason.is_none() {
                return match detail {
                    Some(detail) => {
                        let id = ctx.vm.heap.alloc_string(&detail);
                        Some(Ok(Some(id as u64)))
                    }
                    None => Some(Ok(Some(0))),
                };
            }
            let mut message = file.unwrap_or_default();
            if let Some(other) = other {
                message.push_str(" -> ");
                message.push_str(&other);
            }
            if let Some(reason) = reason {
                if !message.is_empty() {
                    message.push_str(": ");
                }
                message.push_str(&reason);
            }
            if message.is_empty() {
                Some(Ok(Some(0)))
            } else {
                let id = ctx.vm.heap.alloc_string(&message);
                Some(Ok(Some(id as u64)))
            }
        }

        ("java/nio/charset/Charset", "defaultCharset") => {
            let cs_name = ctx
                .vm
                .properties
                .get("file.encoding")
                .cloned()
                .unwrap_or_else(|| "UTF-8".to_string());

            if cs_name.eq_ignore_ascii_case("UTF-8") || cs_name.eq_ignore_ascii_case("UTF8") {
                let utf8 = ctx
                    .vm
                    .get_static_field("Ljava/nio/charset/StandardCharsets;", "UTF_8");

                if utf8 != 0 {
                    return Some(Ok(Some(utf8)));
                }
            }

            let name_id = ctx.vm.heap.alloc_string(&cs_name);
            let mut f = crate::hash::InternalMap::default();
            f.insert(crate::vm::FIELD_NAME.to_string(), name_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/charset/Charset;"),
                fields: f.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/charset/Charset", "forName") => {
            let name_id = ctx.arg(0);
            if name_id == 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            let name = match ctx.vm.heap.get_string(name_id) {
                Some(name) => name.to_string(),
                None => return Some(Err(npe())),
            };

            if !legal_charset_name(&name) {
                return Some(Err(format!("java.nio.charset.IllegalCharsetNameException: {}", name)));
            }

            let canonical = match canonical_charset(&name) {
                Some(canonical) => canonical,
                None => return Some(Err(format!("java.nio.charset.UnsupportedCharsetException: {}", name))),
            };

            let canonical_id = ctx.vm.heap.alloc_string(canonical);
            let mut f = crate::hash::InternalMap::default();
            f.insert(crate::vm::FIELD_NAME.to_string(), canonical_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/charset/Charset;"),
                fields: f.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/charset/Charset", "isSupported") => {
            let name_id = ctx.arg(0);
            if name_id == 0 {
                return Some(Err("java.lang.IllegalArgumentException: Null charset name".to_string()));
            }

            let name = match ctx.vm.heap.get_string(name_id) {
                Some(name) => name.to_string(),
                None => return Some(Err(npe())),
            };

            if !legal_charset_name(&name) {
                return Some(Err(format!("java.nio.charset.IllegalCharsetNameException: {}", name)));
            }

            Some(Ok(Some(canonical_charset(&name).is_some() as u64)))
        }

        ("java/nio/charset/Charset", "name") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let name_id = fields.get(crate::vm::FIELD_NAME).copied().unwrap_or(0);
                return Some(Ok(Some(name_id as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/nio/charset/Charset", "decode") | ("java/nio/charset/CharsetDecoder", "decode") => {
            let this_id = ctx.this();
            let buf_id = ctx.arg(1);
            if buf_id == 0 {
                return Some(Err(npe()));
            }

            let charset_name = charset_name_of(ctx.vm, this_id);
            let state = match buf_state(ctx.vm, buf_id) {
                Some(state) => state,
                None => return Some(Err(npe())),
            };

            let bytes: Vec<u8> = match ctx.vm.heap.get(state.arr) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                    let start = (state.offset + state.position) as usize;
                    let end = (state.offset + state.limit) as usize;
                    b.get(start..end.min(b.len())).unwrap_or(&[]).iter().map(|&x| x as u8).collect()
                }
                _ => Vec::new(),
            };

            let text = match decode_bytes(&bytes, &charset_name) {
                Ok(text) => text,
                Err(e) => return Some(Err(e)),
            };

            set_buf_position(ctx.vm, buf_id, state.limit);

            let chars: Vec<u16> = text.encode_utf16().collect();
            let char_arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("C"),
                data: ArrayData::Char(chars.clone()),
            });

            let id = alloc_char_buffer(ctx.vm, char_arr_id, 0, 0, chars.len() as u32, chars.len() as u32);

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/CharBuffer", "allocate") => {
            let capacity = ctx.arg(0) as i32;
            if capacity < 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }
            if capacity > MAX_BUFFER_BYTES / 2 {
                return Some(Err("java.lang.OutOfMemoryError: capacity too large".to_string()));
            }

            let hb = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("C"),
                data: ArrayData::Char(vec![0; capacity as usize]),
            });
            let id = alloc_char_buffer(ctx.vm, hb, 0, 0, capacity as u32, capacity as u32);
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/CharBuffer", "wrap") => {
            let sig = ctx.sig.unwrap_or("");
            let src = ctx.arg(0);
            if src == 0 {
                return Some(Err(npe()));
            }

            if sig.starts_with("([C") {
                let len = match ctx.vm.heap.get(src) {
                    Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c.len() as u32,
                    _ => return Some(Err(npe())),
                };
                let (off, length) = if sig.starts_with("([CII") {
                    (ctx.arg(1) as i32, ctx.arg(2) as i32)
                } else {
                    (0, len as i32)
                };
                if off < 0 || length < 0 || off + length > len as i32 {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }

                let id = alloc_char_buffer(ctx.vm, src, 0, off as u32, (off + length) as u32, len);
                return Some(Ok(Some(id as u64)));
            }

            // CharSequence wrap: snapshot the characters.
            let text = if let Some(text) = ctx.vm.heap.get_string(src) {
                text.to_string()
            } else if let Some((hb, offset, pos, lim, _)) = char_buffer_state(ctx.vm, src) {
                match ctx.vm.heap.get(hb) {
                    Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
                        String::from_utf16_lossy(&chars[(offset + pos) as usize..(offset + lim) as usize])
                    }
                    _ => return Some(Err(npe())),
                }
            } else {
                return Some(Err(npe()));
            };
            let units: Vec<u16> = text.encode_utf16().collect();
            let total = units.len() as u32;
            let (start, end) = if sig.contains("II") {
                (ctx.arg(1) as i32, ctx.arg(2) as i32)
            } else {
                (0, total as i32)
            };
            if start < 0 || end < start || end > total as i32 {
                return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
            }

            let hb = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("C"),
                data: ArrayData::Char(units),
            });
            let id = alloc_char_buffer(ctx.vm, hb, 0, start as u32, end as u32, total);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(id) {
                fields.insert(crate::vm::FIELD_READONLY.to_string(), 1);
            }
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/CharBuffer", "array") | ("java/nio/CharBuffer", "arrayOffset") => {
            let this_id = ctx.this();
            if buffer_field(ctx, this_id, crate::vm::FIELD_READONLY) != 0 {
                return Some(Err(readonly_err()));
            }
            match char_buffer_state(ctx.vm, this_id) {
                Some((hb, offset, ..)) => Some(Ok(Some(if ctx.method == "array" { hb as u64 } else { offset as u64 }))),
                None => Some(Ok(Some(0))),
            }
        }

        ("java/nio/CharBuffer", "hasArray") => {
            let readonly = buffer_field(ctx, ctx.this(), crate::vm::FIELD_READONLY) != 0;
            Some(Ok(Some(if readonly { 0 } else { 1 })))
        }
        ("java/nio/CharBuffer", "isDirect") => Some(Ok(Some(0))),
        ("java/nio/CharBuffer", "isReadOnly") => {
            Some(Ok(Some(buffer_field(ctx, ctx.this(), crate::vm::FIELD_READONLY) as u64)))
        }

        ("java/nio/CharBuffer", "get") => {
            let this_id = ctx.this();
            let sig = ctx.sig.unwrap_or("");
            let (hb, offset, pos, lim, _) = match char_buffer_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Err(npe())),
            };

            if sig == "()C" {
                if pos >= lim {
                    return Some(Err("java.nio.BufferUnderflowException".to_string()));
                }
                let ch = match ctx.vm.heap.get(hb) {
                    Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => chars[(offset + pos) as usize],
                    _ => 0,
                };
                set_char_position(ctx.vm, this_id, pos + 1);
                return Some(Ok(Some(ch as u64)));
            }

            if sig == "(I)C" {
                let index = ctx.arg(1) as i32;
                if index < 0 || index as u32 >= lim {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }
                let ch = match ctx.vm.heap.get(hb) {
                    Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => chars[(offset + index as u32) as usize],
                    _ => 0,
                };
                return Some(Ok(Some(ch as u64)));
            }

            // get(char[]) and get(char[], offset, length)
            let dst = ctx.arg(1);
            let dst_len = match ctx.vm.heap.get(dst) {
                Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c.len() as i32,
                _ => return Some(Err(npe())),
            };
            let (off, length) = if sig.starts_with("([CII") {
                (ctx.arg(2) as i32, ctx.arg(3) as i32)
            } else {
                (0, dst_len)
            };
            if off < 0 || length < 0 || off + length > dst_len {
                return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
            }
            if length as u32 > lim - pos {
                return Some(Err("java.nio.BufferUnderflowException".to_string()));
            }

            let slice: Vec<u16> = match ctx.vm.heap.get(hb) {
                Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
                    chars[(offset + pos) as usize..(offset + pos + length as u32) as usize].to_vec()
                }
                _ => Vec::new(),
            };
            if let Some(DalvikObject::Array { data: ArrayData::Char(dst_chars), .. }) = ctx.vm.heap.get_mut(dst) {
                dst_chars[off as usize..(off + length) as usize].copy_from_slice(&slice);
            }
            set_char_position(ctx.vm, this_id, pos + length as u32);
            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/CharBuffer", "put") => {
            let this_id = ctx.this();
            if buffer_field(ctx, this_id, crate::vm::FIELD_READONLY) != 0 {
                return Some(Err(readonly_err()));
            }
            let sig = ctx.sig.unwrap_or("");
            let (hb, offset, pos, lim, _) = match char_buffer_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Err(npe())),
            };

            if sig == "(C)Ljava/nio/CharBuffer;" {
                if pos >= lim {
                    return Some(Err("java.nio.BufferOverflowException".to_string()));
                }
                let ch = ctx.arg(1) as u16;
                if let Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) = ctx.vm.heap.get_mut(hb) {
                    chars[(offset + pos) as usize] = ch;
                }
                set_char_position(ctx.vm, this_id, pos + 1);
                return Some(Ok(Some(this_id as u64)));
            }

            if sig == "(IC)Ljava/nio/CharBuffer;" {
                let index = ctx.arg(1) as i32;
                if index < 0 || index as u32 >= lim {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }
                let ch = ctx.arg(2) as u16;
                if let Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) = ctx.vm.heap.get_mut(hb) {
                    chars[(offset + index as u32) as usize] = ch;
                }
                return Some(Ok(Some(this_id as u64)));
            }

            let units: Vec<u16> = if sig.starts_with("([C") {
                let src = ctx.arg(1);
                let all = match ctx.vm.heap.get(src) {
                    Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c.clone(),
                    _ => return Some(Err(npe())),
                };
                if sig.starts_with("([CII") {
                    let (off, length) = (ctx.arg(2) as i32, ctx.arg(3) as i32);
                    if off < 0 || length < 0 || off + length > all.len() as i32 {
                        return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                    }
                    all[off as usize..(off + length) as usize].to_vec()
                } else {
                    all
                }
            } else if sig.starts_with("(Ljava/nio/CharBuffer;)") {
                let src = ctx.arg(1);
                if src == this_id {
                    return Some(Err("java.lang.IllegalArgumentException".to_string()));
                }
                let (shb, soffset, spos, slim, _) = match char_buffer_state(ctx.vm, src) {
                    Some(state) => state,
                    None => return Some(Err(npe())),
                };
                let taken: Vec<u16> = match ctx.vm.heap.get(shb) {
                    Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
                        chars[(soffset + spos) as usize..(soffset + slim) as usize].to_vec()
                    }
                    _ => Vec::new(),
                };
                set_char_position(ctx.vm, src, slim);
                taken
            } else {
                // put(String) and put(CharSequence[, start, end])
                let src = ctx.arg(1);
                let text = if let Some(text) = ctx.vm.heap.get_string(src) {
                    text.to_string()
                } else if let Some((shb, soffset, spos, slim, _)) = char_buffer_state(ctx.vm, src) {
                    match ctx.vm.heap.get(shb) {
                        Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
                            String::from_utf16_lossy(&chars[(soffset + spos) as usize..(soffset + slim) as usize])
                        }
                        _ => return Some(Err(npe())),
                    }
                } else {
                    return Some(Err(npe()));
                };
                let all: Vec<u16> = text.encode_utf16().collect();
                if sig.contains("II") {
                    let (start, end) = (ctx.arg(2) as i32, ctx.arg(3) as i32);
                    if start < 0 || end < start || end > all.len() as i32 {
                        return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                    }
                    all[start as usize..end as usize].to_vec()
                } else {
                    all
                }
            };

            if units.len() as u32 > lim - pos {
                return Some(Err("java.nio.BufferOverflowException".to_string()));
            }
            if let Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) = ctx.vm.heap.get_mut(hb) {
                chars[(offset + pos) as usize..(offset + pos) as usize + units.len()].copy_from_slice(&units);
            }
            set_char_position(ctx.vm, this_id, pos + units.len() as u32);
            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/CharBuffer", "append") => {
            // Appendable.append delegates to put; a null CharSequence
            // appends the four characters "null".
            let this_id = ctx.this();
            if buffer_field(ctx, this_id, crate::vm::FIELD_READONLY) != 0 {
                return Some(Err(readonly_err()));
            }
            let sig = ctx.sig.unwrap_or("");
            let (hb, offset, pos, lim, _) = match char_buffer_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Err(npe())),
            };

            let units: Vec<u16> = if sig.starts_with("(C)") {
                vec![ctx.arg(1) as u16]
            } else {
                let src = ctx.arg(1);
                let text = if src == 0 {
                    "null".to_string()
                } else if let Some(text) = ctx.vm.heap.get_string(src) {
                    text.to_string()
                } else if let Some((shb, soffset, spos, slim, _)) = char_buffer_state(ctx.vm, src) {
                    match ctx.vm.heap.get(shb) {
                        Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
                            String::from_utf16_lossy(&chars[(soffset + spos) as usize..(soffset + slim) as usize])
                        }
                        _ => return Some(Err(npe())),
                    }
                } else {
                    return Some(Err(npe()));
                };
                let all: Vec<u16> = text.encode_utf16().collect();
                if sig.contains("II") {
                    let (start, end) = (ctx.arg(2) as i32, ctx.arg(3) as i32);
                    if start < 0 || end < start || end > all.len() as i32 {
                        return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                    }
                    all[start as usize..end as usize].to_vec()
                } else {
                    all
                }
            };

            if units.len() as u32 > lim - pos {
                return Some(Err("java.nio.BufferOverflowException".to_string()));
            }
            if let Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) = ctx.vm.heap.get_mut(hb) {
                chars[(offset + pos) as usize..(offset + pos) as usize + units.len()].copy_from_slice(&units);
            }
            set_char_position(ctx.vm, this_id, pos + units.len() as u32);
            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/CharBuffer", "read") => {
            // Readable.read(CharBuffer): transfer remaining chars.
            let this_id = ctx.this();
            let target = ctx.arg(1);
            if target == 0 {
                return Some(Err(npe()));
            }
            let (hb, offset, pos, lim, _) = match char_buffer_state(ctx.vm, this_id) {
                Some(state) => state,
                None => return Some(Err(npe())),
            };
            let (thb, toffset, tpos, tlim, _) = match char_buffer_state(ctx.vm, target) {
                Some(state) => state,
                None => return Some(Err(npe())),
            };
            let remaining = lim - pos;
            if remaining == 0 {
                return Some(Ok(Some(0xffffffff)));
            }
            let n = remaining.min(tlim - tpos);
            let slice: Vec<u16> = match ctx.vm.heap.get(hb) {
                Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
                    chars[(offset + pos) as usize..(offset + pos + n) as usize].to_vec()
                }
                _ => Vec::new(),
            };
            if let Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) = ctx.vm.heap.get_mut(thb) {
                chars[(toffset + tpos) as usize..(toffset + tpos + n) as usize].copy_from_slice(&slice);
            }
            set_char_position(ctx.vm, this_id, pos + n);
            set_char_position(ctx.vm, target, tpos + n);
            Some(Ok(Some(n as u64)))
        }

        ("java/nio/CharBuffer", "duplicate") | ("java/nio/CharBuffer", "asReadOnlyBuffer") => {
            let this_id = ctx.this();
            match char_buffer_state(ctx.vm, this_id) {
                Some((hb, offset, pos, lim, cap)) => {
                    let id = alloc_char_buffer(ctx.vm, hb, offset, pos, lim, cap);
                    let mark = buffer_field(ctx, this_id, crate::vm::FIELD_MARK);
                    let readonly = if ctx.method == "asReadOnlyBuffer" { 1 } else { buffer_field(ctx, this_id, crate::vm::FIELD_READONLY) };
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(id) {
                        fields.insert(crate::vm::FIELD_MARK.to_string(), mark);
                        fields.insert(crate::vm::FIELD_READONLY.to_string(), readonly);
                    }
                    Some(Ok(Some(id as u64)))
                }
                None => Some(Err(npe())),
            }
        }

        ("java/nio/CharBuffer", "slice") => {
            match char_buffer_state(ctx.vm, ctx.this()) {
                Some((hb, offset, pos, lim, _)) => {
                    let id = alloc_char_buffer(ctx.vm, hb, offset + pos, 0, lim - pos, lim - pos);
                    Some(Ok(Some(id as u64)))
                }
                None => Some(Err(npe())),
            }
        }

        ("java/nio/CharBuffer", "subSequence") => {
            let (hb, offset, pos, lim, _) = match char_buffer_state(ctx.vm, ctx.this()) {
                Some(state) => state,
                None => return Some(Err(npe())),
            };
            let start = ctx.arg(1) as i32;
            let end = ctx.arg(2) as i32;
            let remaining = (lim - pos) as i32;
            if start < 0 || end < start || end > remaining {
                return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
            }
            let id = alloc_char_buffer(ctx.vm, hb, offset + pos, start as u32, end as u32, remaining as u32);
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/charset/Charset", "encode") | ("java/nio/charset/CharsetEncoder", "encode") => {
            let this_id = ctx.this();
            let input_id = ctx.arg(1);
            if input_id == 0 {
                return Some(Err(npe()));
            }

            let text = if let Some(text) = ctx.vm.heap.get_string(input_id) {
                text.to_string()
            } else if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(input_id) {
                let hb = fields.get("hb").copied().unwrap_or(0);
                let position = fields.get("position").copied().unwrap_or(0) as usize;
                let limit = fields.get("limit").copied().unwrap_or(0) as usize;
                match ctx.vm.heap.get(hb) {
                    Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
                        String::from_utf16_lossy(&chars[position.min(chars.len())..limit.min(chars.len())])
                    }
                    _ => return Some(Err(npe())),
                }
            } else {
                return Some(Err(npe()));
            };

            let charset_name = charset_name_of(ctx.vm, this_id);
            let bytes = match encode_text(&text, &charset_name) {
                Ok(bytes) => bytes,
                Err(e) => return Some(Err(e)),
            };

            let capacity = bytes.len() as u32;
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(bytes.iter().map(|&byte| byte as i8).collect()),
            });

            let state = BufState { arr: arr_id, offset: 0, position: 0, limit: capacity, capacity, le: 0, direct: 0, readonly: 0, short_backed: 0, mark: 0 };
            let id = alloc_buffer(ctx.vm, "Ljava/nio/ByteBuffer;", state);
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/charset/CharsetEncoder", "canEncode") => {
            let this_id = ctx.this();
            let charset_name = charset_name_of(ctx.vm, this_id);
            let charset = match canonical_charset(&charset_name) {
                Some(c) => c,
                None => return Some(Err(format!("java.nio.charset.UnsupportedCharsetException: {}", charset_name))),
            };
            let can = |c: u32| -> bool {
                match charset {
                    "ISO-8859-1" => c <= 0xff,
                    "US-ASCII" => c <= 0x7f,
                    // Unicode charsets encode every scalar; a lone
                    // surrogate half has no encoding.
                    _ => !(0xd800..0xe000).contains(&c),
                }
            };
            let result = if ctx.sig.map(|s| s.contains("(C)")).unwrap_or(false) {
                can(ctx.arg(1))
            } else {
                let input_id = ctx.arg(1);
                if input_id == 0 {
                    return Some(Err(npe()));
                }
                match ctx.vm.heap.get_string(input_id) {
                    Some(text) => text.chars().all(|c| can(c as u32)),
                    None => return Some(Err(npe())),
                }
            };
            Some(Ok(Some(if result { 1 } else { 0 })))
        }

        ("java/nio/charset/CharsetEncoder", "charset") | ("java/nio/charset/CharsetDecoder", "charset") => {
            let this_id = ctx.this();
            let charset_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_CHARSET).copied().unwrap_or(0),
                _ => 0,
            };
            Some(Ok(Some(charset_id as u64)))
        }

        ("java/nio/charset/Charset", "newDecoder") | ("java/nio/charset/Charset", "newEncoder") => {
            let this_id = ctx.this();
            let charset_name = charset_name_of(ctx.vm, this_id);
            let name_id = ctx.vm.heap.alloc_string(&charset_name);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
            fields.insert(crate::vm::FIELD_CHARSET.to_string(), this_id);
            let class_name = if ctx.method == "newDecoder" {
                "Ljava/nio/charset/CharsetDecoder;"
            } else {
                "Ljava/nio/charset/CharsetEncoder;"
            };

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(class_name),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/CharBuffer", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let text = match char_buffer_state(ctx.vm, this_id) {
                Some((hb, offset, position, limit, _)) => match ctx.vm.heap.get(hb) {
                    Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => {
                        let start = ((offset + position) as usize).min(chars.len());
                        let end = ((offset + limit) as usize).min(chars.len());
                        String::from_utf16_lossy(&chars[start..end.max(start)])
                    }
                    _ => String::new(),
                },
                None => String::new(),
            };

            let id = ctx.vm.heap.alloc_string(&text);
            Some(Ok(Some(id as u64)))
        }

        ("java/nio/CharBuffer", "length") | ("java/nio/CharBuffer", "remaining") => {
            let this_id = ctx.this();
            if let Some((_, _, pos, lim, _)) = char_buffer_state(ctx.vm, this_id) {
                return Some(Ok(Some(lim.saturating_sub(pos) as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/nio/CharBuffer", "charAt") => {
            let this_id = ctx.this();
            let index = ctx.arg_i32(1);
            if let Some((hb, offset, position, limit, _)) = char_buffer_state(ctx.vm, this_id) {
                if index < 0 || position + index as u32 >= limit {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }

                if let Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) = ctx.vm.heap.get(hb) {
                    return Some(Ok(Some(chars[(offset + position + index as u32) as usize] as u64)));
                }
            }

            Some(Err("java.lang.IndexOutOfBoundsException".to_string()))
        }
        _ => None,
    }
}

pub(crate) fn byte_buffer_put_byte<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let state = match buf_state(vm, this_id) {
        Some(state) => state,
        None => return Ok(Some(this_id as u64)),
    };

    if state.readonly == 1 {
        return Err(readonly_err());
    }

    check_relative(state.position, state.limit, 1, true)?;
    let byte_value = args.get(1).copied().unwrap_or(0) as i8;
    if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get_mut(state.arr) {
        let start = (state.offset + state.position) as usize;
        if start < b.len() {
            b[start] = byte_value;
        }
    }

    set_buf_position(vm, this_id, state.position + 1);
    Ok(Some(this_id as u64))

}

pub(crate) fn byte_buffer_put_byte_absolute<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let state = match buf_state(vm, this_id) {
        Some(state) => state,
        None => return Ok(Some(this_id as u64)),
    };

    if state.readonly == 1 {
        return Err(readonly_err());
    }

    let index = check_absolute(args.get(1).copied().unwrap_or(0) as i32, state.limit, 1)?;
    let byte_value = args.get(2).copied().unwrap_or(0) as i8;
    if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get_mut(state.arr) {
        let start = (state.offset + index) as usize;
        if start < b.len() {
            b[start] = byte_value;
        }
    }

    Ok(Some(this_id as u64))

}

pub(crate) fn byte_buffer_put_width<'b, const WIDTH: u32, const ABSOLUTE: bool>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let state = match buf_state(vm, this_id) {
        Some(state) => state,
        None => return Ok(Some(this_id as u64)),
    };

    if state.readonly == 1 {
        return Err(readonly_err());
    }

    let index = if ABSOLUTE {
        check_absolute(args.get(1).copied().unwrap_or(0) as i32, state.limit, WIDTH)?
    } else {
        check_relative(state.position, state.limit, WIDTH, true)?;
        state.position
    };

    let value: u64 = if WIDTH == 8 {
        let lo = args.get(if ABSOLUTE { 2 } else { 1 }).copied().unwrap_or(0) as u64;
        let hi = args.get(if ABSOLUTE { 3 } else { 2 }).copied().unwrap_or(0) as u64;
        lo | (hi << 32)
    } else {
        args.get(if ABSOLUTE { 2 } else { 1 }).copied().unwrap_or(0) as u64
    };

    let bytes = if state.le == 1 { value.to_le_bytes() } else { value.to_be_bytes() };
    let slice = if state.le == 1 { &bytes[..WIDTH as usize] } else { &bytes[8 - WIDTH as usize..] };
    if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get_mut(state.arr) {
        let start = (state.offset + index) as usize;
        if start + WIDTH as usize <= b.len() {
            for (i, &byte) in slice.iter().enumerate() {
                b[start + i] = byte as i8;
            }
        }
    }

    if !ABSOLUTE {
        set_buf_position(vm, this_id, state.position + WIDTH);
    }

    Ok(Some(this_id as u64))

}

pub(crate) fn short_buffer_put<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let state = match buf_state(vm, this_id) {
        Some(state) => state,
        None => return Ok(Some(this_id as u64)),
    };

    if state.readonly == 1 {
        return Err(readonly_err());
    }

    check_relative(state.position, state.limit, 1, true)?;
    write_shorts(vm, state, state.position, &[args.get(1).copied().unwrap_or(0) as i16]);
    set_buf_position(vm, this_id, state.position + 1);
    Ok(Some(this_id as u64))

}

pub(crate) fn short_buffer_put_absolute<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let state = match buf_state(vm, this_id) {
        Some(state) => state,
        None => return Ok(Some(this_id as u64)),
    };

    if state.readonly == 1 {
        return Err(readonly_err());
    }

    let index = check_absolute(args.get(1).copied().unwrap_or(0) as i32, state.limit, 1)?;
    write_shorts(vm, state, index, &[args.get(2).copied().unwrap_or(0) as i16]);
    Ok(Some(this_id as u64))

}

pub(crate) fn buffer_remaining<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        let pos = fields.get(crate::vm::FIELD_POSITION).copied().unwrap_or(0);
        let lim = fields.get(crate::vm::FIELD_LIMIT).copied().unwrap_or(0);
        return Ok(Some(lim.saturating_sub(pos) as u64));
    }

    Ok(Some(0))

}

pub(crate) fn buffer_has_remaining<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
    Ok(Some(if buffer_remaining(&mut *call.vm, call.identity, call.args, call.state)? == Some(0) { 0 } else { 1 }))

}

pub(crate) fn buffer_capacity<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        return Ok(Some(fields.get(crate::vm::FIELD_CAPACITY).copied().unwrap_or(0) as u64));
    }

    Ok(Some(0))

}

pub(crate) fn buffer_position<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        return Ok(Some(fields.get(crate::vm::FIELD_POSITION).copied().unwrap_or(0) as u64));
    }

    Ok(Some(0))

}

pub(crate) fn buffer_limit<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        return Ok(Some(fields.get(crate::vm::FIELD_LIMIT).copied().unwrap_or(0) as u64));
    }

    Ok(Some(0))

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffer_checks_distinguish_underflow_overflow_and_index() {
        assert!(check_relative(2, 4, 2, false).is_ok());
        assert!(check_relative(3, 4, 2, false).unwrap_err().contains("BufferUnderflowException"));
        assert!(check_relative(3, 4, 2, true).unwrap_err().contains("BufferOverflowException"));
        assert_eq!(check_absolute(2, 4, 2).unwrap(), 2);
        assert!(check_absolute(3, 4, 2).unwrap_err().contains("IndexOutOfBoundsException"));
        assert!(check_absolute(-1, 4, 1).unwrap_err().contains("IndexOutOfBoundsException"));
        assert!(check_array_bounds(1, 2, 3).is_ok());
        assert!(check_array_bounds(2, 2, 3).is_err());
        assert!(check_array_bounds(0, -1, 3).is_err());
    }

    #[test]
    fn normalize_is_lexical() {
        assert_eq!(normalize_path_str("a/./b/../c"), "a/c");
        assert_eq!(normalize_path_str("../a/../../b"), "../../b");
        assert_eq!(normalize_path_str("/../a//b/"), "/a/b");
        assert_eq!(normalize_path_str("a/.."), "");
        assert_eq!(normalize_path_str("."), "");
        assert_eq!(normalize_path_str(""), "");
        assert_eq!(normalize_path_str("/"), "/");
    }

    #[test]
    fn parent_and_file_name_edges() {
        assert_eq!(file_name_str("/"), None);
        assert_eq!(parent_path_str("/"), None);
        assert_eq!(file_name_str(""), Some(String::new()));
        assert_eq!(parent_path_str(""), None);
        assert_eq!(parent_path_str("a"), None);
        assert_eq!(parent_path_str("/a"), Some("/".to_string()));
        assert_eq!(parent_path_str("a/b/"), Some("a".to_string()));
        assert_eq!(file_name_str("a/b/"), Some("b".to_string()));
    }

    #[test]
    fn listed_paths_keep_forward_slashes() {
        let listed = join_guest_path("probe_nio_dir", "data.txt");
        assert_eq!(listed, "probe_nio_dir/data.txt");
        assert_eq!(file_name_str(&listed), Some("data.txt".to_string()));
        assert_eq!(join_guest_path("/", "data.txt"), "/data.txt");
        let dir = "probe_nio_dir/";
        assert_eq!(join_guest_path(dir, "data.txt"), "probe_nio_dir/data.txt");
        assert_eq!(guest_host_path(r"C:\work\data.txt"), "C:/work/data.txt");
        assert_eq!(guest_host_path(r"\\?\C:\work\data.txt"), "C:/work/data.txt");
        assert_eq!(guest_host_path(r"\\server\share\data.txt"), "//server/share/data.txt");
    }

    #[test]
    fn file_uri_keeps_root_and_decodes_percent() {
        assert_eq!(uri_to_path_str("file:///a%20b/c").unwrap(), "/a b/c");
        assert_eq!(uri_to_path_str("file:/a%20b").unwrap(), "/a b");
        assert_eq!(uri_to_path_str("file://localhost/a").unwrap(), "/a");
        assert!(uri_to_path_str("file://example.com/a").is_err());
        assert!(uri_to_path_str("https://example.com/a").unwrap_err().contains("FileSystemNotFoundException"));
        assert!(percent_decode("/a%zz").is_err());
    }

    #[test]
    fn decode_supports_named_charsets_and_rejects_unknown() {
        assert_eq!(decode_bytes(&[0x41, 0xe9], "ISO-8859-1").unwrap(), "A\u{e9}");
        assert_eq!(decode_bytes(&[0x41, 0xe9], "US-ASCII").unwrap(), "A\u{fffd}");
        assert_eq!(decode_bytes(&[0, 0x41, 0, 0xe9], "UTF-16BE").unwrap(), "A\u{e9}");
        assert_eq!(decode_bytes(&[0x41, 0, 0xe9, 0], "UTF-16LE").unwrap(), "A\u{e9}");
        assert_eq!(decode_bytes(&[0xff, 0xfe, 0x41, 0], "UTF-16").unwrap(), "A");
        assert_eq!(decode_bytes(&[0x41], "UTF-16BE").unwrap(), "\u{fffd}");
        assert!(decode_bytes(&[0x41], "x-no-such-charset").unwrap_err().contains("UnsupportedCharsetException"));
        assert_eq!(canonical_charset("utf8"), Some("UTF-8"));
        assert_eq!(encode_text("A\u{e9}", "US-ASCII").unwrap(), vec![0x41, b'?']);
    }

    #[test]
    fn option_matching_ignores_underscores() {
        let names = vec!["REPLACEEXISTING".to_string(), "NOFOLLOW_LINKS".to_string()];
        assert!(has_option(&names, "REPLACE_EXISTING"));
        assert!(has_option(&names, "NOFOLLOW_LINKS"));
        assert!(!has_option(&names, "CREATE_NEW"));
    }
}
