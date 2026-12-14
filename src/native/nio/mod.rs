use std::path::Path;

use crate::vm::{ArrayData, DalvikObject, NativeResource};
use super::common::{format_arg, get_file_path, to_i8_vec};
use super::context::NativeContext;

fn alloc_path(vm: &mut crate::vm::Vm, path_str: &str) -> u32 {
    let path_id = vm.heap.alloc_string(path_str);
    let mut fields = crate::fast_hash::FastHashMap::default();
    fields.insert("path".to_string(), path_id);
    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/nio/file/Path;"),
        fields: fields.into(),
    })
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
                if let Some(&inner) = fields.get("_view_of") {
                    if inner != 0 && inner != cur {
                        cur = inner;
                        continue;
                    }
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

    if let Some(DalvikObject::Instance { class_name, fields }) = vm.heap.get(id) {
        if class_name.contains("StringBuilder") || class_name.contains("StringBuffer") {
            if let Some(&vid) = fields.get("value") {
                if let Some(s) = vm.heap.get_string(vid) {
                    return s.to_string();
                }
            }
        }
    }

    format_arg(vm, "LL", &[id])
}

fn options_append(vm: &crate::vm::Vm, options_id: u32) -> bool {
    if let Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) = vm.heap.get(options_id) {
        for &oid in ids {
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(oid) {
                if let Some(&name_id) = fields.get("name") {
                    if vm.heap.get_string(name_id) == Some("APPEND") {
                        return true;
                    }
                }
            }
        }
    }

    false
}

fn charset_name_of(vm: &crate::vm::Vm, id: u32) -> String {
    if let Some(s) = vm.heap.get_string(id) {
        return s.to_string();
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(id) {
        if let Some(&name_id) = fields.get("name") {
            if let Some(s) = vm.heap.get_string(name_id) {
                return s.to_string();
            }
        }
    }

    String::new()
}

fn decode_text(bytes: &[u8], charset_name: &str) -> String {
    match charset_name.to_ascii_uppercase().replace('-', "").as_str() {
        "ISO88591" => bytes.iter().map(|&b| b as char).collect(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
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

fn buffer_field(ctx: &NativeContext, id: u32, name: &str) -> u32 {
    match ctx.vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(name).copied().unwrap_or(0),
        _ => 0,
    }
}

fn option_named(ctx: &NativeContext, name: &str) -> bool {
    ctx.args.iter().any(|&a| {
        if let Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) = ctx.vm.heap.get(a) {
            return ids.iter().any(|&oid| {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(oid) {
                    if let Some(&name_id) = fields.get("name") {
                        return ctx.vm.heap.get_string(name_id) == Some(name);
                    }
                }

                false
            });
        }

        false
    })
}

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/nio/ByteBuffer", "allocate") | ("java/nio/ByteBuffer", "allocateDirect") => {
            let cap_i32 = ctx.arg(0) as i32;
            if cap_i32 < 0 {
                return Some(Err("java.lang.IllegalArgumentException: Negative capacity".to_string()));
            }

            if cap_i32 > MAX_BUFFER_BYTES {
                return Some(Err("java.lang.OutOfMemoryError: capacity too large".to_string()));
            }

            let cap = cap_i32 as usize;
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(vec![0i8; cap]),
            });

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("_array".to_string(), arr_id);
            fields.insert("_offset".to_string(), 0);
            fields.insert("_position".to_string(), 0);
            fields.insert("_limit".to_string(), cap as u32);
            fields.insert("_capacity".to_string(), cap as u32);
            fields.insert("_le".to_string(), 0);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/ByteBuffer;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/ByteBuffer", "wrap") => {
            let arr_id = ctx.arg(0);
            let len = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) => b.len() as u32,
                _ => 0,
            };

            if arr_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let (offset, length) = if ctx.args.len() >= 3 {
                let off = ctx.arg(1) as i32;
                let length = ctx.arg(2) as i32;
                if off < 0 || length < 0 || off as i64 + length as i64 > len as i64 {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }

                (off as u32, length as u32)
            } else {
                (0, len)
            };

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("_array".to_string(), arr_id);
            fields.insert("_offset".to_string(), 0);
            fields.insert("_position".to_string(), offset);
            fields.insert("_limit".to_string(), offset + length);
            fields.insert("_capacity".to_string(), len);
            fields.insert("_le".to_string(), 0);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/ByteBuffer;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/ByteBuffer", "get")
        | ("java/nio/ByteBuffer", "getShort")
        | ("java/nio/ByteBuffer", "getInt") => {
            let this_id = ctx.this();
            let width: u32 = match ctx.method {
                "getShort" => 2,
                "getInt" => 4,
                _ => 1,
            };

            let abs_idx = match ctx.shorty {
                "BI" | "SI" | "II" => ctx.args.get(1).copied(),
                _ => None,
            };

            if ctx.shorty.starts_with('L') {
                let dst_id = ctx.arg(1);
                let (arr_id, offset, position) = match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => (
                        fields.get("_array").copied().unwrap_or(0),
                        fields.get("_offset").copied().unwrap_or(0),
                        fields.get("_position").copied().unwrap_or(0),
                    ),
                    _ => return Some(Ok(Some(this_id as u64))),
                };

                let src_bytes: Vec<i8> = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array {
                        data: ArrayData::Byte(b),
                        ..
                    }) => b.clone(),
                    _ => Vec::new(),
                };

                let (dst_off, dst_len) = if ctx.args.len() >= 4 {
                    (ctx.arg(2) as usize, ctx.arg(3) as usize)
                } else if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = ctx.vm.heap.get(dst_id) {
                    (0, dst.len())
                } else {
                    (0, 0)
                };

                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(dst),
                    ..
                }) = ctx.vm.heap.get_mut(dst_id)
                {
                    let avail = src_bytes.len().saturating_sub((offset + position) as usize);
                    let n = dst_len.min(avail);

                    for i in 0..n {
                        if dst_off + i < dst.len() {
                            dst[dst_off + i] = src_bytes[(offset + position) as usize + i];
                        }
                    }

                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id)
                    {
                        fields.insert("_position".to_string(), position + n as u32);
                    }
                }

                return Some(Ok(Some(this_id as u64)));
            }

            let (arr_id, offset, position, le) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("_array").copied().unwrap_or(0),
                    fields.get("_offset").copied().unwrap_or(0),
                    fields.get("_position").copied().unwrap_or(0),
                    fields.get("_le").copied().unwrap_or(0),
                ),
                _ => return Some(Ok(Some(0))),
            };

            let idx = abs_idx.unwrap_or(position);
            let bytes: Vec<i8> = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) => {
                    let s = (offset + idx) as usize;

                    b.get(s..s + width as usize).unwrap_or(&[]).to_vec()
                }
                _ => Vec::new(),
            };

            if abs_idx.is_none() {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_position".to_string(), position + width);
                }
            }

            let mut val: u32 = 0;
            if le == 1 {
                for (i, &b) in bytes.iter().enumerate() {
                    val |= ((b as u32) & 0xff) << (8 * i);
                }
            } else {
                for &b in bytes.iter() {
                    val = (val << 8) | ((b as u32) & 0xff);
                }
            }

            let ret = if ctx.method == "get" && width == 1 {
                (val as i8) as i32 as u64
            } else if ctx.method == "getShort" && width == 2 {
                (val as i16) as i32 as u64
            } else {
                val as u64
            };

            Some(Ok(Some(ret)))
        }

        ("java/nio/ByteBuffer", "getLong") => {
            let this_id = ctx.this();
            let abs_idx = if ctx.shorty == "JI" { ctx.args.get(1).copied() } else { None };
            let (arr_id, offset, position, le) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("_array").copied().unwrap_or(0),
                    fields.get("_offset").copied().unwrap_or(0),
                    fields.get("_position").copied().unwrap_or(0),
                    fields.get("_le").copied().unwrap_or(0),
                ),
                _ => return Some(Ok(Some(0))),
            };

            let idx = abs_idx.unwrap_or(position);
            let bytes: Vec<u8> = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                    let s = (offset + idx) as usize;

                    b.get(s..s + 8).unwrap_or(&[]).iter().map(|&x| x as u8).collect()
                }
                _ => Vec::new(),
            };

            if abs_idx.is_none() {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_position".to_string(), position + 8);
                }
            }

            let mut val_bytes = [0u8; 8];
            for (i, &b) in bytes.iter().enumerate().take(8) {
                val_bytes[i] = b;
            }

            let val = if le == 1 {
                u64::from_le_bytes(val_bytes)
            } else {
                u64::from_be_bytes(val_bytes)
            };

            Some(Ok(Some(val)))
        }

        ("java/nio/ShortBuffer", "wrap") => {
            let arr_id = ctx.this();
            let len = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Short(s),
                    ..
                }) => s.len() as u32,
                _ => 0,
            };

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("_array".to_string(), arr_id);
            fields.insert("_short_backed".to_string(), 1);
            fields.insert("_offset".to_string(), 0);
            fields.insert("_position".to_string(), 0);
            fields.insert("_limit".to_string(), len);
            fields.insert("_capacity".to_string(), len);
            fields.insert("_le".to_string(), 0);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/ShortBuffer;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/ByteBuffer", "asShortBuffer") => {
            let this_id = ctx.this();
            let (arr_id, offset, position, limit, le) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("_array").copied().unwrap_or(0),
                    fields.get("_offset").copied().unwrap_or(0),
                    fields.get("_position").copied().unwrap_or(0),
                    fields.get("_limit").copied().unwrap_or(0),
                    fields.get("_le").copied().unwrap_or(0),
                ),
                _ => return Some(Ok(Some(0))),
            };

            let short_cap = limit.saturating_sub(position) / 2;
            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("_array".to_string(), arr_id);
            fields.insert("_short_backed".to_string(), 0);
            fields.insert("_offset".to_string(), offset + position);
            fields.insert("_position".to_string(), 0);
            fields.insert("_limit".to_string(), short_cap);
            fields.insert("_capacity".to_string(), short_cap);
            fields.insert("_le".to_string(), le);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/ShortBuffer;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/ShortBuffer", "get") => {
            let this_id = ctx.this();
            let abs_idx = match ctx.shorty {
                "SI" => ctx.args.get(1).copied(),
                _ => None,
            };

            let (arr_id, short_backed, offset, position, limit, le) = match ctx.vm.heap.get(this_id)
            {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("_array").copied().unwrap_or(0),
                    fields.get("_short_backed").copied().unwrap_or(0),
                    fields.get("_offset").copied().unwrap_or(0),
                    fields.get("_position").copied().unwrap_or(0),
                    fields.get("_limit").copied().unwrap_or(0),
                    fields.get("_le").copied().unwrap_or(0),
                ),
                _ => return Some(Ok(Some(0))),
            };

            let idx = abs_idx.unwrap_or(position);
            if idx >= limit {
                return Some(Err(
                    "java.lang.IndexOutOfBoundsException: ShortBuffer.get".to_string()
                ));
            }

            if short_backed == 1 {
                let val = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array {
                        data: ArrayData::Short(s),
                        ..
                    }) => s.get((offset + idx) as usize).copied().unwrap_or(0),
                    _ => 0,
                };

                if abs_idx.is_none() {
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id)
                    {
                        fields.insert("_position".to_string(), position + 1);
                    }
                }

                return Some(Ok(Some(((val as i32) as u32) as u64)));
            }

            let bytes: [u8; 2] = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) => {
                    let s = (offset + idx * 2) as usize;
                    [
                        (b.get(s).copied().unwrap_or(0) as u8),
                        (b.get(s + 1).copied().unwrap_or(0) as u8),
                    ]
                }
                _ => [0, 0],
            };

            if abs_idx.is_none() {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_position".to_string(), position + 1);
                }
            }

            let raw = if le == 1 {
                u16::from_le_bytes(bytes)
            } else {
                u16::from_be_bytes(bytes)
            };

            Some(Ok(Some(((raw as i16) as i32) as u32 as u64)))
        }

        ("java/nio/ShortBuffer", "put") => {
            let this_id = ctx.this();
            let (arr_id, short_backed, offset, position, _limit, le) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("_array").copied().unwrap_or(0),
                    fields.get("_short_backed").copied().unwrap_or(0),
                    fields.get("_offset").copied().unwrap_or(0),
                    fields.get("_position").copied().unwrap_or(0),
                    fields.get("_limit").copied().unwrap_or(0),
                    fields.get("_le").copied().unwrap_or(0),
                ),
                _ => return Some(Ok(Some(this_id as u64))),
            };

            if ctx.shorty == "LIS" || (ctx.args.len() == 3 && ctx.shorty.starts_with("LI")) {
                let index = ctx.arg(1) as usize;
                let val = ctx.arg(2) as i16;

                if short_backed == 1 {
                    if let Some(DalvikObject::Array { data: ArrayData::Short(s), .. }) = ctx.vm.heap.get_mut(arr_id) {
                        let idx = offset as usize + index;
                        if idx < s.len() {
                            s[idx] = val;
                        }
                    }
                } else if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(arr_id) {
                    let idx = offset as usize + index * 2;
                    if idx + 1 < b.len() {
                        let bytes = if le == 1 { val.to_le_bytes() } else { val.to_be_bytes() };

                        b[idx] = bytes[0] as i8;
                        b[idx + 1] = bytes[1] as i8;
                    }
                }
            } else if ctx.shorty.starts_with("LS") || ctx.shorty == "S" {
                let val = ctx.arg(1) as i16;
                if short_backed == 1 {
                    if let Some(DalvikObject::Array { data: ArrayData::Short(s), .. }) = ctx.vm.heap.get_mut(arr_id) {
                        let idx = (offset + position) as usize;
                        if idx < s.len() {
                            s[idx] = val;
                        }
                    }
                } else if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(arr_id) {
                    let idx = (offset + position * 2) as usize;

                    if idx + 1 < b.len() {
                        let bytes = if le == 1 { val.to_le_bytes() } else { val.to_be_bytes() };
                        b[idx] = bytes[0] as i8;
                        b[idx + 1] = bytes[1] as i8;
                    }
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_position".to_string(), position + 1);
                }
            } else if let Some(DalvikObject::Array { .. }) = ctx.vm.heap.get(ctx.arg(1)) {
                let src_id = ctx.arg(1);
                let src_off = if ctx.args.len() > 2 { ctx.arg(2) as usize } else { 0 };
                let src_len = if ctx.args.len() > 3 {
                    ctx.arg(3) as usize
                } else if let Some(DalvikObject::Array { data: ArrayData::Short(s), .. }) = ctx.vm.heap.get(src_id) {
                    s.len()
                } else {
                    0
                };

                let src_shorts: Vec<i16> = match ctx.vm.heap.get(src_id) {
                    Some(DalvikObject::Array { data: ArrayData::Short(s), .. }) => {
                        s.get(src_off..src_off + src_len).unwrap_or(&[]).to_vec()
                    }
                    _ => Vec::new(),
                };

                if short_backed == 1 {
                    if let Some(DalvikObject::Array { data: ArrayData::Short(dst), .. }) = ctx.vm.heap.get_mut(arr_id) {
                        let dst_start = (offset + position) as usize;
                        for (i, &v) in src_shorts.iter().enumerate() {
                            if dst_start + i < dst.len() {
                                dst[dst_start + i] = v;
                            }
                        }
                    }
                } else if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = ctx.vm.heap.get_mut(arr_id) {
                    let dst_start = (offset + position * 2) as usize;
                    for (i, &v) in src_shorts.iter().enumerate() {
                        let idx = dst_start + i * 2;

                        if idx + 1 < dst.len() {
                            let bytes = if le == 1 { v.to_le_bytes() } else { v.to_be_bytes() };
                            dst[idx] = bytes[0] as i8;
                            dst[idx + 1] = bytes[1] as i8;
                        }
                    }
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_position".to_string(), position + src_shorts.len() as u32);
                }
            } else if let Some(DalvikObject::Instance { .. }) = ctx.vm.heap.get(ctx.arg(1)) {
                let src_id = ctx.arg(1);
                let (src_arr, src_short_backed, src_off, src_pos, src_lim, src_le) = match ctx.vm.heap.get(src_id) {
                    Some(DalvikObject::Instance { fields, .. }) => (
                        fields.get("_array").copied().unwrap_or(0),
                        fields.get("_short_backed").copied().unwrap_or(0),
                        fields.get("_offset").copied().unwrap_or(0),
                        fields.get("_position").copied().unwrap_or(0),
                        fields.get("_limit").copied().unwrap_or(0),
                        fields.get("_le").copied().unwrap_or(0),
                    ),
                    _ => (0, 0, 0, 0, 0, 0),
                };

                let count = src_lim.saturating_sub(src_pos) as usize;
                let mut vals = Vec::with_capacity(count);

                if src_short_backed == 1 {
                    if let Some(DalvikObject::Array { data: ArrayData::Short(s), .. }) = ctx.vm.heap.get(src_arr) {
                        for i in 0..count {
                            vals.push(s.get((src_off + src_pos) as usize + i).copied().unwrap_or(0));
                        }
                    }
                } else if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(src_arr) {
                    for i in 0..count {
                        let idx = (src_off + (src_pos as usize + i) as u32 * 2) as usize;
                        let bytes = [b.get(idx).copied().unwrap_or(0) as u8, b.get(idx + 1).copied().unwrap_or(0) as u8];
                        let val = if src_le == 1 { i16::from_le_bytes(bytes) } else { i16::from_be_bytes(bytes) };

                        vals.push(val);
                    }
                }

                if short_backed == 1 {
                    if let Some(DalvikObject::Array { data: ArrayData::Short(dst), .. }) = ctx.vm.heap.get_mut(arr_id) {
                        let dst_start = (offset + position) as usize;
                        for (i, &v) in vals.iter().enumerate() {
                            if dst_start + i < dst.len() {
                                dst[dst_start + i] = v;
                            }
                        }
                    }
                } else if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = ctx.vm.heap.get_mut(arr_id) {
                    let dst_start = (offset + position * 2) as usize;
                    for (i, &v) in vals.iter().enumerate() {
                        let idx = dst_start + i * 2;

                        if idx + 1 < dst.len() {
                            let bytes = if le == 1 { v.to_le_bytes() } else { v.to_be_bytes() };
                            dst[idx] = bytes[0] as i8;
                            dst[idx + 1] = bytes[1] as i8;
                        }
                    }
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_position".to_string(), position + count as u32);
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(src_id) {
                    fields.insert("_position".to_string(), src_lim);
                }
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/ByteBuffer" | "java/nio/ShortBuffer", "order") => {
            let this_id = ctx.this();
            if (ctx.args.len() > 1 && !ctx.shorty.starts_with('L')) || ctx.shorty == "LL" {
                let order_id = ctx.arg(1);
                let is_le = match ctx.vm.heap.get(order_id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        fields.get("ordinal").copied().unwrap_or(0) == 1
                    }

                    _ => false,
                };

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_le".to_string(), if is_le { 1 } else { 0 });
                }

                Some(Ok(Some(this_id as u64)))
            } else {
                let is_le = match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        fields.get("_le").copied().unwrap_or(0) == 1
                    }
                    _ => false,
                };

                let ord_field = if is_le { "LITTLE_ENDIAN" } else { "BIG_ENDIAN" };
                let val = ctx.vm.get_static_field("Ljava/nio/ByteOrder;", ord_field);
                Some(Ok(Some(val)))
            }
        }

        ("java/nio/ByteBuffer" | "java/nio/ShortBuffer", "array") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                return Some(Ok(Some(fields.get("_array").copied().unwrap_or(0) as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/nio/ByteBuffer" | "java/nio/ShortBuffer", "arrayOffset") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                return Some(Ok(Some(fields.get("_offset").copied().unwrap_or(0) as u64)));
            }

            Some(Ok(Some(0)))
        }
        ("java/nio/ByteBuffer" | "java/nio/ShortBuffer", "hasArray") => Some(Ok(Some(1))),
        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer", "position") => {
            let this_id = ctx.this();
            if ctx.shorty.starts_with("LI") || ctx.shorty == "VI" {
                let pos = ctx.arg(1) as i32;
                let limit = buffer_field(ctx, this_id, "_limit") as i32;
                if pos < 0 || pos > limit {
                    return Some(Err("java.lang.IllegalArgumentException: Invalid position".to_string()));
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_position".to_string(), pos as u32);
                }

                Some(Ok(Some(this_id as u64)))
            } else if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                Some(Ok(Some(
                    fields.get("_position").copied().unwrap_or(0) as u64
                )))
            } else {
                Some(Ok(Some(0)))
            }
        }

        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer", "limit") => {
            let this_id = ctx.this();
            if ctx.shorty.starts_with("LI") || ctx.shorty == "VI" {
                let lim = ctx.arg(1) as i32;
                let capacity = buffer_field(ctx, this_id, "_capacity") as i32;
                if lim < 0 || lim > capacity {
                    return Some(Err("java.lang.IllegalArgumentException: Invalid limit".to_string()));
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_limit".to_string(), lim as u32);
                    let pos = fields.get("_position").copied().unwrap_or(0);
                    if pos > lim as u32 {
                        fields.insert("_position".to_string(), lim as u32);
                    }
                }

                Some(Ok(Some(this_id as u64)))
            } else if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                Some(Ok(Some(fields.get("_limit").copied().unwrap_or(0) as u64)))
            } else {
                Some(Ok(Some(0)))
            }
        }

        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer", "capacity") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                Some(Ok(Some(fields.get("_capacity").copied().unwrap_or(0) as u64)))
            } else {
                Some(Ok(Some(0)))
            }
        }

        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer", "remaining") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let pos = fields.get("_position").copied().unwrap_or(0);
                let lim = fields.get("_limit").copied().unwrap_or(0);

                Some(Ok(Some(lim.saturating_sub(pos) as u64)))
            } else {
                Some(Ok(Some(0)))
            }
        }

        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer", "hasRemaining") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let pos = fields.get("_position").copied().unwrap_or(0);
                let lim = fields.get("_limit").copied().unwrap_or(0);

                Some(Ok(Some(if pos < lim { 1 } else { 0 })))
            } else {
                Some(Ok(Some(0)))
            }
        }

        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer", "rewind")
        | ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer", "flip") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                if ctx.method == "flip" {
                    let pos = fields.get("_position").copied().unwrap_or(0);
                    fields.insert("_limit".to_string(), pos);
                }

                fields.insert("_position".to_string(), 0);
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/Buffer" | "java/nio/ByteBuffer" | "java/nio/ShortBuffer" | "java/nio/IntBuffer", "clear") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cap = fields.get("_capacity").copied().unwrap_or(0);
                fields.insert("_position".to_string(), 0);
                fields.insert("_limit".to_string(), cap);
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/ByteBuffer", "compact") => {
            let this_id = ctx.this();
            let (arr_id, offset, position, limit, capacity) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("_array").copied().unwrap_or(0),
                    fields.get("_offset").copied().unwrap_or(0),
                    fields.get("_position").copied().unwrap_or(0),
                    fields.get("_limit").copied().unwrap_or(0),
                    fields.get("_capacity").copied().unwrap_or(0),
                ),
                _ => return Some(Ok(Some(0))),
            };

            let backing = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => 0,
            };

            let src_start = (offset as usize).saturating_add(position as usize).min(backing);
            let count = (limit.saturating_sub(position) as usize).min(backing.saturating_sub(src_start));
            let dst_start = (offset as usize).min(backing);

            if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(arr_id) {
                b.copy_within(src_start..src_start + count, dst_start);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("_position".to_string(), count as u32);
                fields.insert("_limit".to_string(), capacity);
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/ByteBuffer", "slice") => {
            let this_id = ctx.this();
            let (arr_id, offset, position, limit, le) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("_array").copied().unwrap_or(0),
                    fields.get("_offset").copied().unwrap_or(0),
                    fields.get("_position").copied().unwrap_or(0),
                    fields.get("_limit").copied().unwrap_or(0),
                    fields.get("_le").copied().unwrap_or(0),
                ),
                _ => return Some(Ok(Some(0))),
            };

            let rem = limit.saturating_sub(position);
            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("_array".to_string(), arr_id);
            fields.insert("_offset".to_string(), offset + position);
            fields.insert("_position".to_string(), 0);
            fields.insert("_limit".to_string(), rem);
            fields.insert("_capacity".to_string(), rem);
            fields.insert("_le".to_string(), le);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/ByteBuffer;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/ByteBuffer", "duplicate") | ("java/nio/ByteBuffer", "asReadOnlyBuffer") => {
            let this_id = ctx.this();
            let (arr_id, offset, position, limit, capacity, le) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("_array").copied().unwrap_or(0),
                    fields.get("_offset").copied().unwrap_or(0),
                    fields.get("_position").copied().unwrap_or(0),
                    fields.get("_limit").copied().unwrap_or(0),
                    fields.get("_capacity").copied().unwrap_or(0),
                    fields.get("_le").copied().unwrap_or(0),
                ),
                _ => return Some(Ok(Some(0))),
            };

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("_array".to_string(), arr_id);
            fields.insert("_offset".to_string(), offset);
            fields.insert("_position".to_string(), position);
            fields.insert("_limit".to_string(), limit);
            fields.insert("_capacity".to_string(), capacity);
            fields.insert("_le".to_string(), le);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/ByteBuffer;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/ByteBuffer", "put") => {
            let this_id = ctx.this();
            let (arr_id, offset, position) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("_array").copied().unwrap_or(0),
                    fields.get("_offset").copied().unwrap_or(0),
                    fields.get("_position").copied().unwrap_or(0),
                ),
                _ => return Some(Ok(Some(this_id as u64))),
            };

            if ctx.shorty == "LIB" || (ctx.args.len() == 3 && ctx.shorty.starts_with("LI")) {
                let index = ctx.arg(1) as usize;
                let byte_val = ctx.arg(2) as i8;

                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(arr_id) {
                    let idx = offset as usize + index;
                    if idx < b.len() {
                        b[idx] = byte_val;
                    }
                }
            } else if ctx.shorty.starts_with("LB") || ctx.shorty == "B" {
                let byte_val = ctx.arg(1) as i8;
                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(arr_id) {
                    let idx = (offset + position) as usize;

                    if idx < b.len() {
                        b[idx] = byte_val;
                    }
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_position".to_string(), position + 1);
                }
            } else if let Some(DalvikObject::Array { .. }) = ctx.vm.heap.get(ctx.arg(1)) {
                let src_id = ctx.arg(1);
                let src_off = if ctx.args.len() > 2 { ctx.arg(2) as usize } else { 0 };
                let src_len = if ctx.args.len() > 3 {
                    ctx.arg(3) as usize
                } else if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(src_id) {
                    b.len()
                } else {
                    0
                };

                let src_bytes: Vec<i8> = match ctx.vm.heap.get(src_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        b.get(src_off..src_off + src_len).unwrap_or(&[]).to_vec()
                    }
                    _ => Vec::new(),
                };

                if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = ctx.vm.heap.get_mut(arr_id) {
                    let dst_start = (offset + position) as usize;
                    for (i, &v) in src_bytes.iter().enumerate() {
                        if dst_start + i < dst.len() {
                            dst[dst_start + i] = v;
                        }
                    }
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_position".to_string(), position + src_bytes.len() as u32);
                }
            } else if let Some(DalvikObject::Instance { .. }) = ctx.vm.heap.get(ctx.arg(1)) {
                let src_id = ctx.arg(1);
                let (src_arr, src_off, src_pos, src_lim) = match ctx.vm.heap.get(src_id) {
                    Some(DalvikObject::Instance { fields, .. }) => (
                        fields.get("_array").copied().unwrap_or(0),
                        fields.get("_offset").copied().unwrap_or(0),
                        fields.get("_position").copied().unwrap_or(0),
                        fields.get("_limit").copied().unwrap_or(0),
                    ),
                    _ => (0, 0, 0, 0),
                };

                let rem = src_lim.saturating_sub(src_pos) as usize;
                let src_bytes: Vec<i8> = match ctx.vm.heap.get(src_arr) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        let s = (src_off + src_pos) as usize;

                        b.get(s..s + rem).unwrap_or(&[]).to_vec()
                    }
                    _ => Vec::new(),
                };

                if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = ctx.vm.heap.get_mut(arr_id) {
                    let dst_start = (offset + position) as usize;
                    for (i, &v) in src_bytes.iter().enumerate() {
                        if dst_start + i < dst.len() {
                            dst[dst_start + i] = v;
                        }
                    }
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_position".to_string(), position + rem as u32);
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(src_id) {
                    fields.insert("_position".to_string(), src_pos + rem as u32);
                }
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/ByteBuffer", "putShort") => {
            let this_id = ctx.this();
            let (arr_id, offset, position, le) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("_array").copied().unwrap_or(0),
                    fields.get("_offset").copied().unwrap_or(0),
                    fields.get("_position").copied().unwrap_or(0),
                    fields.get("_le").copied().unwrap_or(0),
                ),
                _ => return Some(Ok(Some(this_id as u64))),
            };

            let (idx, val) = if ctx.shorty.starts_with("LIS") {
                (ctx.arg(1), ctx.arg(2) as u16)
            } else {
                (position, ctx.arg(1) as u16)
            };

            let b = if le == 1 { val.to_le_bytes() } else { val.to_be_bytes() };
            if let Some(DalvikObject::Array { data: ArrayData::Byte(arr), .. }) = ctx.vm.heap.get_mut(arr_id) {
                let start = (offset + idx) as usize;
                if start + 1 < arr.len() {
                    arr[start] = b[0] as i8;
                    arr[start + 1] = b[1] as i8;
                }
            }

            if !ctx.shorty.starts_with("LIS") {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_position".to_string(), position + 2);
                }
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/ByteBuffer", "putInt") => {
            let this_id = ctx.this();
            let (arr_id, offset, position, le) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("_array").copied().unwrap_or(0),
                    fields.get("_offset").copied().unwrap_or(0),
                    fields.get("_position").copied().unwrap_or(0),
                    fields.get("_le").copied().unwrap_or(0),
                ),
                _ => return Some(Ok(Some(this_id as u64))),
            };

            let (idx, val) = if ctx.shorty.starts_with("LII") {
                (ctx.arg(1), ctx.arg(2))
            } else {
                (position, ctx.arg(1))
            };

            let b = if le == 1 { val.to_le_bytes() } else { val.to_be_bytes() };
            if let Some(DalvikObject::Array { data: ArrayData::Byte(arr), .. }) = ctx.vm.heap.get_mut(arr_id) {
                let start = (offset + idx) as usize;
                for i in 0..4 {
                    if start + i < arr.len() {
                        arr[start + i] = b[i] as i8;
                    }
                }
            }

            if !ctx.shorty.starts_with("LII") {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_position".to_string(), position + 4);
                }
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/ByteBuffer", "putLong") => {
            let this_id = ctx.this();
            let (arr_id, offset, position, le) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("_array").copied().unwrap_or(0),
                    fields.get("_offset").copied().unwrap_or(0),
                    fields.get("_position").copied().unwrap_or(0),
                    fields.get("_le").copied().unwrap_or(0),
                ),
                _ => return Some(Ok(Some(this_id as u64))),
            };

            let (idx, val) = if ctx.shorty.starts_with("LIJ") {
                (ctx.arg(1), ctx.arg_u64(2))
            } else {
                (position, ctx.arg_u64(1))
            };

            let b = if le == 1 { val.to_le_bytes() } else { val.to_be_bytes() };
            if let Some(DalvikObject::Array { data: ArrayData::Byte(arr), .. }) = ctx.vm.heap.get_mut(arr_id) {
                let start = (offset + idx) as usize;
                for i in 0..8 {
                    if start + i < arr.len() {
                        arr[start + i] = b[i] as i8;
                    }
                }
            }

            if !ctx.shorty.starts_with("LIJ") {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_position".to_string(), position + 8);
                }
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/channels/FileChannel", "position") => {
            let this_id = ctx.this();
            let raf_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("raf").copied().unwrap_or(0),
                _ => 0,
            };

            if buffer_field(ctx, this_id, "closed") != 0 || buffer_field(ctx, raf_id, "closed") != 0 {
                return Some(Err("java.nio.channels.ClosedChannelException".to_string()));
            }

            if ctx.shorty.starts_with("LJ") || ctx.shorty == "VJ" {
                let pos = ctx.arg_u64(1);
                if (pos as i64) < 0 {
                    return Some(Err("java.lang.IllegalArgumentException: Negative position".to_string()));
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(raf_id) {
                    fields.insert("pos".to_string(), (pos & 0xffffffff) as u32);
                    fields.insert("pos_hi".to_string(), (pos >> 32) as u32);
                }

                Some(Ok(Some(this_id as u64)))
            } else {
                let pos = match ctx.vm.heap.get(raf_id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        let low = fields.get("pos").copied().unwrap_or(0) as u64;
                        let high = fields.get("pos_hi").copied().unwrap_or(0) as u64;

                        low | (high << 32)
                    }
                    _ => 0,
                };

                Some(Ok(Some(pos)))
            }
        }

        ("java/nio/channels/FileChannel", "size") => {
            let this_id = ctx.this();
            let raf_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("raf").copied().unwrap_or(0),
                _ => 0,
            };

            if buffer_field(ctx, this_id, "closed") != 0 || buffer_field(ctx, raf_id, "closed") != 0 {
                return Some(Err("java.nio.channels.ClosedChannelException".to_string()));
            }

            let len = match ctx.vm.heap.get(raf_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields
                    .get("path")
                    .and_then(|&pid| ctx.vm.heap.get_string(pid))
                    .and_then(|p| std::fs::metadata(p).ok())
                    .map(|m| m.len())
                    .unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(len)))
        }

        ("java/nio/channels/FileChannel", "read") => {
            let this_id = ctx.this();
            let buf_id = ctx.arg(1);
            let raf_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("raf").copied().unwrap_or(0),
                _ => 0,
            };

            let (path_opt, pos) = match ctx.vm.heap.get(raf_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let p = fields.get("path").and_then(|&pid| ctx.vm.heap.get_string(pid)).map(|s| s.to_string());
                    let low = fields.get("pos").copied().unwrap_or(0) as u64;
                    let high = fields.get("pos_hi").copied().unwrap_or(0) as u64;

                    (p, low | (high << 32))
                }
                _ => (None, 0),
            };

            let (arr_id, offset, position, limit) = match ctx.vm.heap.get(buf_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("_array").copied().unwrap_or(0),
                    fields.get("_offset").copied().unwrap_or(0),
                    fields.get("_position").copied().unwrap_or(0),
                    fields.get("_limit").copied().unwrap_or(0),
                ),
                _ => (0, 0, 0, 0),
            };

            if buffer_field(ctx, this_id, "closed") != 0 || buffer_field(ctx, raf_id, "closed") != 0 {
                return Some(Err("java.nio.channels.ClosedChannelException".to_string()));
            }

            let backing = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let start = (offset as usize).saturating_add(position as usize);
            let rem = (limit.saturating_sub(position) as usize).min(backing.saturating_sub(start));
            if rem == 0 {
                return Some(Ok(Some(0)));
            }

            let _ = path_opt;
            use std::io::{Seek, Read};
            let mut read_buf = vec![0u8; rem];
            let read_ok = match ctx.vm.open_files.get_mut(&raf_id) {
                Some(file) => match file.seek(std::io::SeekFrom::Start(pos)).and_then(|_| file.read(&mut read_buf)) {
                    Ok(n) => Some(n),
                    Err(e) => return Some(Err(format!("java.io.IOException: {}", e))),
                },
                None => return Some(Err("java.nio.channels.ClosedChannelException".to_string())),
            };

            if let Some(n) = read_ok {
                if n == 0 {
                    return Some(Ok(Some(0xffffffff)));
                }

                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(arr_id) {
                    let start = (offset + position) as usize;
                    for i in 0..n {
                        if start + i < b.len() {
                            b[start + i] = read_buf[i] as i8;
                        }
                    }
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(buf_id) {
                    fields.insert("_position".to_string(), position + n as u32);
                }

                let new_pos = pos + n as u64;
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(raf_id) {
                    fields.insert("pos".to_string(), (new_pos & 0xffffffff) as u32);
                    fields.insert("pos_hi".to_string(), (new_pos >> 32) as u32);
                }

                return Some(Ok(Some(n as u64)));
            }

            Some(Ok(Some(0xffffffff)))
        }

        ("java/nio/channels/FileChannel", "write") => {
            let this_id = ctx.this();
            let buf_id = ctx.arg(1);
            let raf_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("raf").copied().unwrap_or(0),
                _ => 0,
            };

            let (path_opt, pos) = match ctx.vm.heap.get(raf_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let p = fields.get("path").and_then(|&pid| ctx.vm.heap.get_string(pid)).map(|s| s.to_string());
                    let low = fields.get("pos").copied().unwrap_or(0) as u64;
                    let high = fields.get("pos_hi").copied().unwrap_or(0) as u64;

                    (p, low | (high << 32))
                }
                _ => (None, 0),
            };

            let (arr_id, offset, position, limit) = match ctx.vm.heap.get(buf_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("_array").copied().unwrap_or(0),
                    fields.get("_offset").copied().unwrap_or(0),
                    fields.get("_position").copied().unwrap_or(0),
                    fields.get("_limit").copied().unwrap_or(0),
                ),
                _ => (0, 0, 0, 0),
            };

            if buffer_field(ctx, this_id, "closed") != 0 || buffer_field(ctx, raf_id, "closed") != 0 {
                return Some(Err("java.nio.channels.ClosedChannelException".to_string()));
            }

            let backing = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let start = (offset as usize).saturating_add(position as usize);
            let rem = (limit.saturating_sub(position) as usize).min(backing.saturating_sub(start));
            if rem == 0 {
                return Some(Ok(Some(0)));
            }

            let _ = path_opt;
            let slice: Vec<u8> = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                    let start = (offset + position) as usize;
                    b.get(start..start + rem)
                        .unwrap_or(&[])
                        .iter()
                        .map(|&x| x as u8)
                        .collect()
                }
                _ => Vec::new(),
            };

            use std::io::{Seek, Write};
            let written = match ctx.vm.open_files.get_mut(&raf_id) {
                Some(file) => match file.seek(std::io::SeekFrom::Start(pos)).and_then(|_| file.write_all(&slice)) {
                    Ok(()) => true,
                    Err(e) => return Some(Err(format!("java.io.IOException: {}", e))),
                },
                None => return Some(Err("java.nio.channels.ClosedChannelException".to_string())),
            };

            if written {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(buf_id) {
                    fields.insert("_position".to_string(), position + rem as u32);
                }

                let new_pos = pos + rem as u64;
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(raf_id) {
                    fields.insert("pos".to_string(), (new_pos & 0xffffffff) as u32);
                    fields.insert("pos_hi".to_string(), (new_pos >> 32) as u32);
                }

                return Some(Ok(Some(rem as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/nio/channels/FileChannel", "close") => {
            let this_id = ctx.this();
            let raf_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("raf").copied().unwrap_or(0),
                _ => 0,
            };

            ctx.vm.open_files.remove(&raf_id);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("closed".to_string(), 1);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(raf_id) {
                fields.insert("closed".to_string(), 1);
            }

            Some(Ok(None))
        }

        ("java/nio/file/Paths", "get") => {
            let first_id = ctx.this();
            let mut path_str = ctx.vm.heap.get_string(first_id)
                .map(|s| s.to_string())
                .or_else(|| {
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(first_id) {
                        fields.get("string")
                            .and_then(|&id| ctx.vm.heap.get_string(id))
                            .map(|u| {
                                u.strip_prefix("file:///")
                                    .or_else(|| u.strip_prefix("file://"))
                                    .or_else(|| u.strip_prefix("file:"))
                                    .unwrap_or(u)
                                    .to_string()
                            })
                    } else {
                        None
                    }
                })
                .unwrap_or_default();

            if ctx.args.len() > 1 {
                let more_id = ctx.arg(1);
                if let Some(DalvikObject::Array {
                    data: ArrayData::Object(parts),
                    ..
                }) = ctx.vm.heap.get(more_id)
                {
                    for &p_id in parts {
                        if let Some(part) = ctx.vm.heap.get_string(p_id) {
                            if !path_str.is_empty()
                                && !path_str.ends_with('/')
                                && !path_str.ends_with('\\')
                            {
                                path_str.push('/');
                            }

                            path_str.push_str(part);
                        }
                    }
                }
            }

            let path_id = ctx.vm.heap.alloc_string(&path_str);
            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("path".to_string(), path_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/file/Path;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Path", "toString") => {
            let this_id = ctx.this();
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let id = ctx.vm.heap.alloc_string(&p);

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Path", "toFile") => {
            let this_id = ctx.this();
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let path_id = ctx.vm.heap.alloc_string(&p);
            let mut fields = crate::fast_hash::FastHashMap::default();

            fields.insert("path".to_string(), path_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/File;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Path", "toAbsolutePath") => {
            let this_id = ctx.this();
            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/file/Path", "toRealPath") | ("java/nio/file/Path", "normalize") => {
            let this_id = ctx.this();
            Some(Ok(Some(this_id as u64)))
        }

        ("java/nio/file/Path", "getFileName") => {
            let this_id = ctx.this();
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let fname = Path::new(&p)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");

            let path_id = ctx.vm.heap.alloc_string(fname);
            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("path".to_string(), path_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/file/Path;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Path", "getParent") => {
            let this_id = ctx.this();
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();

            if let Some(parent) = Path::new(&p).parent().and_then(|n| n.to_str()) {
                let path_id = ctx.vm.heap.alloc_string(parent);
                let mut fields = crate::fast_hash::FastHashMap::default();
                fields.insert("path".to_string(), path_id);

                let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/nio/file/Path;"),
                    fields: fields.into(),
                });

                Some(Ok(Some(id as u64)))
            } else {
                Some(Ok(Some(0)))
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
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let other = ctx
                .vm
                .heap
                .get_string(other_id)
                .map(|s| s.to_string())
                .or_else(|| get_file_path(ctx.vm, other_id))
                .unwrap_or_default();

            if other.is_empty() {
                return Some(Ok(Some(1)));
            }

            let mine = path_elements(&p);
            let theirs = path_elements(&other);
            let other_rooted = other.starts_with('/');
            let result = if ctx.method == "startsWith" {
                (!other_rooted || p.starts_with('/')) && theirs.len() <= mine.len() && mine[..theirs.len()] == theirs[..]
            } else if other_rooted {
                p.starts_with('/') && mine == theirs
            } else {
                theirs.len() <= mine.len() && mine[mine.len() - theirs.len()..] == theirs[..]
            };

            Some(Ok(Some(if result { 1 } else { 0 })))
        }

        ("java/nio/file/Path", "resolve") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let base = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let other = ctx
                .vm
                .heap
                .get_string(other_id)
                .map(|s| s.to_string())
                .or_else(|| get_file_path(ctx.vm, other_id))
                .unwrap_or_default();

            let resolved = if other.is_empty() {
                base.clone()
            } else if other.starts_with('/') {
                other.clone()
            } else if base.is_empty() {
                other.clone()
            } else if base.ends_with('/') {
                format!("{}{}", base, other)
            } else {
                format!("{}/{}", base, other)
            };

            if resolved == base {
                return Some(Ok(Some(this_id as u64)));
            }

            let path_id = ctx.vm.heap.alloc_string(&resolved);
            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("path".to_string(), path_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/file/Path;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Files", "exists") => {
            let path_id = ctx.this();
            let p = get_file_path(ctx.vm, path_id).unwrap_or_default();
            let exists = Path::new(&p).exists();

            Some(Ok(Some(if exists { 1 } else { 0 })))
        }

        ("java/nio/file/Files", "isRegularFile") => {
            let path_id = ctx.this();
            let p = get_file_path(ctx.vm, path_id).unwrap_or_default();
            let is_file = Path::new(&p).is_file();

            Some(Ok(Some(if is_file { 1 } else { 0 })))
        }

        ("java/nio/file/Files", "isDirectory") => {
            let path_id = ctx.this();
            let p = get_file_path(ctx.vm, path_id).unwrap_or_default();
            let is_dir = Path::new(&p).is_dir();

            Some(Ok(Some(if is_dir { 1 } else { 0 })))
        }

        ("java/nio/file/Files", "size") => {
            let path_id = ctx.this();
            let p = get_file_path(ctx.vm, path_id).unwrap_or_default();
            match std::fs::metadata(&p) {
                Ok(m) => Some(Ok(Some(m.len()))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Err(format!("java.nio.file.NoSuchFileException: {}", p))),
                Err(e) => Some(Err(format!("java.io.IOException: {}: {}", p, e))),
            }
        }

        ("java/nio/file/Files", "readAllBytes") => {
            let path_id = ctx.this();
            let p = get_file_path(ctx.vm, path_id).unwrap_or_default();
            let bytes = match read_file_capped(&p) {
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
            let path_id = ctx.this();
            let p = get_file_path(ctx.vm, path_id).unwrap_or_default();
            let bytes = match read_file_capped(&p) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(to_i8_vec(&bytes)),
            });

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("buf".to_string(), arr_id);
            fields.insert("pos".to_string(), 0);
            fields.insert("count".to_string(), bytes.len() as u32);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/ByteArrayInputStream;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Files", "readAllLines") => {
            let path_id = ctx.this();
            let p = get_file_path(ctx.vm, path_id).unwrap_or_default();
            let bytes = match read_file_capped(&p) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };

            let charset_name = if ctx.args.len() > 1 { charset_name_of(ctx.vm, ctx.arg(1)) } else { String::new() };
            let text = decode_text(&bytes, &charset_name);
            let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
            let mut lines: Vec<&str> = normalized.split('\n').collect();

            if normalized.is_empty() || normalized.ends_with('\n') {
                lines.pop();
            }

            let mut fields = crate::vm::InstanceFields::default();
            for (i, line) in lines.iter().enumerate() {
                let line_id = ctx.vm.heap.alloc_string(line);
                fields.set_elem((i) as usize, line_id);
            }

            fields.set_coll_len((lines.len() as u32) as usize);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields: fields,
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/file/Files", "write") => {
            let path_id = ctx.this();
            let p = get_file_path(ctx.vm, path_id).unwrap_or_default();

            if p.is_empty() {
                return Some(Err("java.nio.file.NoSuchFileException: ".to_string()));
            }

            let append = ctx.args.iter().skip(2).any(|&a| options_append(ctx.vm, a));
            if ctx.sig_has_param("Ljava/lang/Iterable;") {
                let elems = iterable_elements(ctx.vm, ctx.arg(1));
                let charset_name = if ctx.sig_has_param("Ljava/nio/Charset;") { charset_name_of(ctx.vm, ctx.arg(2)) } else { String::new() };
                let mut text = String::new();

                for &eid in &elems {
                    text.push_str(&element_text(ctx.vm, eid));
                    text.push('\n');
                }

                let data = if charset_name.to_ascii_uppercase().replace('-', "") == "ISO88591" {
                    text.chars().map(|c| c as u32 as u8).collect::<Vec<u8>>()
                } else {
                    text.into_bytes()
                };

                let result = if append {
                    use std::io::Write as _;
                    std::fs::OpenOptions::new().create(true).append(true).open(&p).and_then(|mut f| f.write_all(&data))
                } else {
                    std::fs::write(&p, &data)
                };

                if let Err(e) = result {
                    return Some(Err(format!("java.io.IOException: {}: {}", p, e)));
                }

                return Some(Ok(Some(path_id as u64)));
            }

            let bytes_id = ctx.arg(1);
            let mut data: Vec<u8> = Vec::new();

            if let Some(DalvikObject::Array {
                data: ArrayData::Byte(bytes),
                ..
            }) = ctx.vm.heap.get(bytes_id)
            {
                data.extend(bytes.iter().map(|&b| b as u8));
            } else if let Some(DalvikObject::Array {
                data: ArrayData::Int(ints),
                ..
            }) = ctx.vm.heap.get(bytes_id)
            {
                data.extend(ints.iter().map(|&i| i as u8));
            }

            let result = if append {
                use std::io::Write as _;
                std::fs::OpenOptions::new().create(true).append(true).open(&p).and_then(|mut f| f.write_all(&data))
            } else {
                std::fs::write(&p, &data)
            };

            if let Err(e) = result {
                return Some(Err(format!("java.io.IOException: {}: {}", p, e)));
            }

            Some(Ok(Some(path_id as u64)))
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
                    Ok(entry) => entry_paths.push(entry.path()),
                    Err(e) => return Some(Err(format!("java.io.IOException: {}: {}", p, e))),
                }
            }

            entry_paths.sort();
            let mut paths = Vec::new();

            for ep in entry_paths {
                if let Some(s) = ep.to_str() {
                    let str_id = ctx.vm.heap.alloc_string(s);
                    let mut fields = crate::fast_hash::FastHashMap::default();
                    fields.insert("path".to_string(), str_id);

                    let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                        class_name: crate::vm::intern_class_name("Ljava/nio/file/Path;"),
                        fields: fields.into(),
                    });

                    paths.push(id);
                }
            }

            let stream_id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::Stream(paths)));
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
            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("path".to_string(), str_id);
            fields.insert("append".to_string(), if append { 1 } else { 0 });
            fields.insert("closed".to_string(), 0);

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
            let src_id = ctx.arg(0);
            let dst_id = ctx.arg(1);
            let src = match get_file_path(ctx.vm, src_id) {
                Some(p) => p,
                None => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let dst = match get_file_path(ctx.vm, dst_id) {
                Some(p) => p,
                None => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            if !Path::new(&src).exists() {
                return Some(Err(format!("java.nio.file.NoSuchFileException: {}", src)));
            }

            let replace = option_named(ctx, "REPLACE_EXISTING");
            if Path::new(&dst).exists() && !replace {
                return Some(Err(format!("java.nio.file.FileAlreadyExistsException: {}", dst)));
            }

            let result = if ctx.method == "copy" {
                std::fs::copy(&src, &dst).map(|_| ())
            } else {
                if replace && Path::new(&dst).is_dir() && !Path::new(&dst).is_symlink() {
                    std::fs::remove_dir(&dst).and_then(|_| std::fs::rename(&src, &dst))
                } else {
                    std::fs::rename(&src, &dst)
                }
            };

            match result {
                Ok(()) => Some(Ok(Some(dst_id as u64))),
                Err(e) => Some(Err(format!("java.io.IOException: {}: {}", dst, e))),
            }
        }

        ("java/nio/file/FileSystemException", "<init>")
        | ("java/nio/file/NoSuchFileException", "<init>") => {
            let this_id = ctx.this();
            let file_id = ctx.arg(1);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("file".to_string(), file_id);
            }

            Some(Ok(None))
        }

        ("java/nio/file/FileSystemException", "getFile")
        | ("java/nio/file/NoSuchFileException", "getFile") => {
            let this_id = ctx.this();
            let file_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
            {
                fields.get("file").copied().unwrap_or(0)
            } else {
                0
            };

            Some(Ok(Some(file_id as u64)))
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
            let mut f = crate::fast_hash::FastHashMap::default();
            f.insert("name".to_string(), name_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/charset/Charset;"),
                fields: f.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/charset/Charset", "forName") => {
            let name_id = ctx.this();
            if name_id == 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            let raw_name = ctx.vm.heap.get_string(name_id).unwrap_or("").to_string();
            let name = raw_name.to_ascii_uppercase().replace('-', "");
            if raw_name.is_empty() || !raw_name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'+')) {
                return Some(Err(format!("java.nio.charset.IllegalCharsetNameException: {}", raw_name)));
            }

            if !matches!(name.as_str(), "UTF8" | "UTF16" | "UTF16BE" | "UTF16LE" | "UTF32" | "UTF32BE" | "UTF32LE" | "USASCII" | "ISO88591") {
                return Some(Err(format!("java.nio.charset.UnsupportedCharsetException: {}", raw_name)));
            }

            let mut f = crate::fast_hash::FastHashMap::default();
            f.insert("name".to_string(), name_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/charset/Charset;"),
                fields: f.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/charset/Charset", "name") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let name_id = fields.get("name").copied().unwrap_or(0);
                return Some(Ok(Some(name_id as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/nio/charset/Charset", "decode") => {
            let buf_id = ctx.arg(1);
            let (arr_id, pos, lim) = if let Some(DalvikObject::Instance { fields, .. }) =
                ctx.vm.heap.get(buf_id)
            {
                let arr = fields.get("_array").copied().unwrap_or(0);
                let p = fields.get("_position").copied().unwrap_or(0) as usize;
                let l = fields.get("_limit").copied().unwrap_or(0) as usize;

                (arr, p, l)
            } else {
                (0, 0, 0)
            };

            let bytes: Vec<u8> = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) => b
                    .get(pos..lim.min(b.len()))
                    .unwrap_or(&[])
                    .iter()
                    .map(|&x| x as u8)
                    .collect(),
                _ => vec![],
            };

            let s = String::from_utf8_lossy(&bytes);
            let chars: Vec<u16> = s.encode_utf16().collect();
            let char_arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("C"),
                data: ArrayData::Char(chars.clone()),
            });

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("hb".to_string(), char_arr_id);
            fields.insert("offset".to_string(), 0);
            fields.insert("position".to_string(), 0);
            fields.insert("limit".to_string(), chars.len() as u32);
            fields.insert("capacity".to_string(), chars.len() as u32);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/CharBuffer;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/nio/CharBuffer", "array") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let hb = fields.get("hb").copied().unwrap_or(0);
                return Some(Ok(Some(hb as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/nio/CharBuffer", "remaining") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let lim = fields.get("limit").copied().unwrap_or(0);
                let pos = fields.get("position").copied().unwrap_or(0);

                return Some(Ok(Some(lim.saturating_sub(pos) as u64)));
            }

            Some(Ok(Some(0)))
        }
        _ => None,
    }
}
