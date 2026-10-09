use std::path::Path;

use crate::vm::{ArrayData, DalvikObject};
use super::common::{get_file_path, to_i8_vec};
use super::context::NativeContext;

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/nio/ByteBuffer", "wrap") => {
            let arr_id = ctx.this();
            let len = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) => b.len() as u32,
                _ => 0,
            };
            let mut fields = std::collections::HashMap::new();
            fields.insert("_array".to_string(), arr_id);
            fields.insert("_offset".to_string(), 0);
            fields.insert("_position".to_string(), 0);
            fields.insert("_limit".to_string(), len);
            fields.insert("_capacity".to_string(), len);
            fields.insert("_le".to_string(), 0);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/nio/ByteBuffer;".to_string(),
                fields,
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
                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(dst),
                    ..
                }) = ctx.vm.heap.get_mut(dst_id)
                {
                    let n = dst
                        .len()
                        .min(src_bytes.len().saturating_sub((offset + position) as usize));
                    for i in 0..n {
                        dst[i] = src_bytes[(offset + position) as usize + i];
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
        ("java/nio/ShortBuffer", "wrap") => {
            let arr_id = ctx.this();
            let len = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Short(s),
                    ..
                }) => s.len() as u32,
                _ => 0,
            };
            let mut fields = std::collections::HashMap::new();
            fields.insert("_array".to_string(), arr_id);
            fields.insert("_short_backed".to_string(), 1);
            fields.insert("_offset".to_string(), 0);
            fields.insert("_position".to_string(), 0);
            fields.insert("_limit".to_string(), len);
            fields.insert("_capacity".to_string(), len);
            fields.insert("_le".to_string(), 0);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/nio/ShortBuffer;".to_string(),
                fields,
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
            let mut fields = std::collections::HashMap::new();
            fields.insert("_array".to_string(), arr_id);
            fields.insert("_short_backed".to_string(), 0);
            fields.insert("_offset".to_string(), offset + position);
            fields.insert("_position".to_string(), 0);
            fields.insert("_limit".to_string(), short_cap);
            fields.insert("_capacity".to_string(), short_cap);
            fields.insert("_le".to_string(), le);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/nio/ShortBuffer;".to_string(),
                fields,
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
        ("java/nio/ByteBuffer", "order") => {
            let this_id = ctx.this();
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
        }
        ("java/nio/ByteBuffer", "array") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                return Some(Ok(Some(fields.get("_array").copied().unwrap_or(0) as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/nio/ByteBuffer", "arrayOffset") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                return Some(Ok(Some(fields.get("_offset").copied().unwrap_or(0) as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/nio/ByteBuffer", "hasArray") => Some(Ok(Some(1))),
        ("java/nio/Buffer", "position") | ("java/nio/ByteBuffer", "position") => {
            let this_id = ctx.this();
            if ctx.shorty.starts_with("LI") || ctx.shorty == "VI" {
                let pos = ctx.arg(1);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_position".to_string(), pos);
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
        ("java/nio/Buffer", "limit") | ("java/nio/ByteBuffer", "limit") => {
            let this_id = ctx.this();
            if ctx.shorty.starts_with("LI") || ctx.shorty == "VI" {
                let lim = ctx.arg(1);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("_limit".to_string(), lim);
                }
                Some(Ok(Some(this_id as u64)))
            } else if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                Some(Ok(Some(fields.get("_limit").copied().unwrap_or(0) as u64)))
            } else {
                Some(Ok(Some(0)))
            }
        }
        ("java/nio/Buffer", "capacity") | ("java/nio/ByteBuffer", "capacity") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                Some(Ok(Some(fields.get("_capacity").copied().unwrap_or(0) as u64)))
            } else {
                Some(Ok(Some(0)))
            }
        }
        ("java/nio/Buffer", "remaining") | ("java/nio/ByteBuffer", "remaining") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let pos = fields.get("_position").copied().unwrap_or(0);
                let lim = fields.get("_limit").copied().unwrap_or(0);
                Some(Ok(Some(lim.saturating_sub(pos) as u64)))
            } else {
                Some(Ok(Some(0)))
            }
        }
        ("java/nio/Buffer", "hasRemaining") | ("java/nio/ByteBuffer", "hasRemaining") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let pos = fields.get("_position").copied().unwrap_or(0);
                let lim = fields.get("_limit").copied().unwrap_or(0);
                Some(Ok(Some(if pos < lim { 1 } else { 0 })))
            } else {
                Some(Ok(Some(0)))
            }
        }
        ("java/nio/Buffer", "rewind")
        | ("java/nio/Buffer", "flip")
        | ("java/nio/ByteBuffer", "rewind")
        | ("java/nio/ByteBuffer", "flip") => {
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
                let more_id = ctx.args[1];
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
            let mut fields = std::collections::HashMap::new();
            fields.insert("path".to_string(), path_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/nio/file/Path;".to_string(),
                fields,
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
            let mut fields = std::collections::HashMap::new();
            fields.insert("path".to_string(), path_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/io/File;".to_string(),
                fields,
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
            let mut fields = std::collections::HashMap::new();
            fields.insert("path".to_string(), path_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/nio/file/Path;".to_string(),
                fields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/nio/file/Path", "getParent") => {
            let this_id = ctx.this();
            let p = get_file_path(ctx.vm, this_id).unwrap_or_default();
            if let Some(parent) = Path::new(&p).parent().and_then(|n| n.to_str()) {
                let path_id = ctx.vm.heap.alloc_string(parent);
                let mut fields = std::collections::HashMap::new();
                fields.insert("path".to_string(), path_id);
                let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: "Ljava/nio/file/Path;".to_string(),
                    fields,
                });
                Some(Ok(Some(id as u64)))
            } else {
                Some(Ok(Some(0)))
            }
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
            let mut fields = std::collections::HashMap::new();
            fields.insert("path".to_string(), path_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/nio/file/Path;".to_string(),
                fields,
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
            let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            Some(Ok(Some(len)))
        }
        ("java/nio/file/Files", "readAllBytes") => {
            let path_id = ctx.this();
            let p = get_file_path(ctx.vm, path_id).unwrap_or_default();
            let bytes = std::fs::read(&p).unwrap_or_default();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(to_i8_vec(&bytes)),
            });
            Some(Ok(Some(arr_id as u64)))
        }
        ("java/nio/file/Files", "newInputStream") => {
            let path_id = ctx.this();
            let p = get_file_path(ctx.vm, path_id).unwrap_or_default();
            let bytes = std::fs::read(&p).unwrap_or_default();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "B".to_string(),
                data: ArrayData::Byte(to_i8_vec(&bytes)),
            });
            let mut fields = std::collections::HashMap::new();
            fields.insert("buf".to_string(), arr_id);
            fields.insert("pos".to_string(), 0);
            fields.insert("count".to_string(), bytes.len() as u32);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/io/ByteArrayInputStream;".to_string(),
                fields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/nio/file/Files", "write") => {
            let path_id = ctx.this();
            let bytes_id = ctx.arg(1);
            let p = get_file_path(ctx.vm, path_id).unwrap_or_default();
            if !p.is_empty() {
                if let Some(parent) = Path::new(&p).parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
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
                let _ = std::fs::write(&p, &data);
            }
            Some(Ok(Some(path_id as u64)))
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
                .map(|s| s.as_str())
                .unwrap_or("UTF-8");
            if cs_name.eq_ignore_ascii_case("UTF-8") || cs_name.eq_ignore_ascii_case("UTF8") {
                let utf8 = ctx
                    .vm
                    .get_static_field("Ljava/nio/charset/StandardCharsets;", "UTF_8");
                if utf8 != 0 {
                    return Some(Ok(Some(utf8)));
                }
            }
            let name_id = ctx.vm.heap.alloc_string(cs_name);
            let mut f = std::collections::HashMap::new();
            f.insert("name".to_string(), name_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/nio/charset/Charset;".to_string(),
                fields: f,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/nio/charset/Charset", "forName") => {
            let name_id = ctx.this();
            let mut f = std::collections::HashMap::new();
            f.insert("name".to_string(), name_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/nio/charset/Charset;".to_string(),
                fields: f,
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
                element_type: "C".to_string(),
                data: ArrayData::Char(chars.clone()),
            });
            let mut fields = std::collections::HashMap::new();
            fields.insert("hb".to_string(), char_arr_id);
            fields.insert("offset".to_string(), 0);
            fields.insert("position".to_string(), 0);
            fields.insert("limit".to_string(), chars.len() as u32);
            fields.insert("capacity".to_string(), chars.len() as u32);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/nio/CharBuffer;".to_string(),
                fields,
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
