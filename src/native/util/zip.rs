use crate::vm::{ArrayData, DalvikObject};
use super::super::common::{get_file_path, get_file_path_id, to_i8_vec};
use super::super::context::NativeContext;

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/util/zip/ZipFile", "<init>") => {
            let this_id = ctx.this();
            let path_str = if ctx.args.len() > 1 {
                let arg = ctx.args[1];
                ctx.vm
                    .heap
                    .get_string(arg)
                    .map(|s| s.to_string())
                    .or_else(|| get_file_path(ctx.vm, arg))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let path_id = ctx.vm.heap.alloc_string(&path_str);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("path".to_string(), path_id);
            }
            Some(Ok(None))
        }
        ("java/util/zip/ZipFile", "getEntry") => {
            let this_id = ctx.this();
            let name_id = ctx.arg(1);
            let name = ctx.vm.heap.get_string(name_id).unwrap_or("").to_string();
            let clean_name = name.replace('\\', "/");
            let path_str = get_file_path(ctx.vm, this_id).unwrap_or_default();
            if let Ok(file) = std::fs::File::open(&path_str) {
                let reader = std::io::BufReader::new(file);
                if let Ok(mut archive) = zip::ZipArchive::new(reader) {
                    if let Ok(zf) = archive.by_name(&clean_name) {
                        let is_dir = zf.is_dir();
                        let size = zf.size();
                        let mut f = std::collections::HashMap::new();
                        f.insert("name".to_string(), name_id);
                        f.insert("is_dir".to_string(), if is_dir { 1 } else { 0 });
                        f.insert("size_low".to_string(), size as u32);
                        f.insert("size_high".to_string(), (size >> 32) as u32);
                        if let Some(path_id) = get_file_path_id(ctx.vm, this_id) {
                            f.insert("path".to_string(), path_id);
                        }
                        let entry_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                            class_name: "Ljava/util/zip/ZipEntry;".to_string(),
                            fields: f,
                        });
                        return Some(Ok(Some(entry_id as u64)));
                    }
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/util/zip/ZipFile", "getInputStream") => {
            let this_id = ctx.this();
            let entry_id = ctx.arg(1);
            let entry_name = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(entry_id) {
                fields
                    .get("name")
                    .and_then(|&nid| ctx.vm.heap.get_string(nid))
                    .unwrap_or("")
                    .to_string()
            } else {
                String::new()
            };
            let clean_name = entry_name.replace('\\', "/");
            let path_str = get_file_path(ctx.vm, this_id)
                .or_else(|| get_file_path(ctx.vm, entry_id))
                .unwrap_or_default();
            if let Ok(file) = std::fs::File::open(&path_str) {
                let reader = std::io::BufReader::new(file);
                if let Ok(mut archive) = zip::ZipArchive::new(reader) {
                    if let Ok(mut zf) = archive.by_name(&clean_name) {
                        use std::io::Read;
                        let mut bytes = Vec::new();
                        if zf.read_to_end(&mut bytes).is_ok() {
                            let len = bytes.len();
                            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                                element_type: "[B".to_string(),
                                data: ArrayData::Byte(to_i8_vec(&bytes)),
                            });
                            let mut stream_fields = std::collections::HashMap::new();
                            stream_fields.insert("buf".to_string(), arr_id);
                            stream_fields.insert("pos".to_string(), 0);
                            stream_fields.insert("count".to_string(), len as u32);
                            let stream_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                                class_name: "Ljava/io/ByteArrayInputStream;".to_string(),
                                fields: stream_fields,
                            });
                            return Some(Ok(Some(stream_id as u64)));
                        }
                    }
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/util/zip/ZipFile", "entries") => {
            let this_id = ctx.this();
            let path_str = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let mut entry_ids = Vec::new();
            if let Ok(file) = std::fs::File::open(&path_str) {
                let reader = std::io::BufReader::new(file);
                if let Ok(archive) = zip::ZipArchive::new(reader) {
                    entry_ids.reserve(archive.len());
                    let path_id = get_file_path_id(ctx.vm, this_id).unwrap_or(0);
                    for name in archive.file_names() {
                        let is_dir = name.ends_with('/');
                        let name_id = ctx.vm.heap.alloc_string(name);
                        let mut f = std::collections::HashMap::with_capacity(3);
                        f.insert("name".to_string(), name_id);
                        f.insert("is_dir".to_string(), if is_dir { 1 } else { 0 });
                        f.insert("path".to_string(), path_id);
                        let entry_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                            class_name: "Ljava/util/zip/ZipEntry;".to_string(),
                            fields: f,
                        });
                        entry_ids.push(entry_id);
                    }
                }
            }
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "Ljava/util/zip/ZipEntry;".to_string(),
                data: ArrayData::Object(entry_ids),
            });
            let mut enum_fields = std::collections::HashMap::new();
            enum_fields.insert("elements".to_string(), arr_id);
            enum_fields.insert("cursor".to_string(), 0);
            let enum_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/zip/ZipFile$ZipFileEnumeration;".to_string(),
                fields: enum_fields,
            });
            Some(Ok(Some(enum_id as u64)))
        }
        ("java/util/zip/ZipFile", "size") => {
            let this_id = ctx.this();
            let path_str = get_file_path(ctx.vm, this_id).unwrap_or_default();
            if let Ok(file) = std::fs::File::open(&path_str) {
                let reader = std::io::BufReader::new(file);
                if let Ok(archive) = zip::ZipArchive::new(reader) {
                    return Some(Ok(Some(archive.len() as u64)));
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/util/zip/ZipFile", "getName") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let path_id = fields.get("path").copied().unwrap_or(0);
                return Some(Ok(Some(path_id as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/util/zip/ZipFile", "close") => Some(Ok(None)),
        ("java/util/zip/ZipEntry", "<init>") => {
            let this_id = ctx.this();
            let name_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("name".to_string(), name_id);
            }
            Some(Ok(None))
        }
        ("java/util/zip/ZipEntry", "getName") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let name_id = fields.get("name").copied().unwrap_or(0);
                return Some(Ok(Some(name_id as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/util/zip/ZipEntry", "isDirectory") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let is_dir = fields.get("is_dir").copied().unwrap_or(0);
                return Some(Ok(Some(is_dir as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/util/zip/ZipEntry", "getSize") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&low) = fields.get("size_low") {
                    let high = fields.get("size_high").copied().unwrap_or(0) as u64;
                    return Some(Ok(Some((low as u64) | (high << 32))));
                }
            }
            Some(Ok(Some(0xffffffffffffffff)))
        }
        ("java/util/zip/ZipEntry", "getTime") => Some(Ok(Some(0))),
        ("java/util/zip/ZipEntry", "setTime") => Some(Ok(None)),
        (c, "hasMoreElements") if c.ends_with("Enumeration") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let arr_id = fields.get("elements").copied().unwrap_or(0);
                let cursor = fields.get("cursor").copied().unwrap_or(0) as usize;
                if let Some(DalvikObject::Array {
                    data: ArrayData::Object(elems),
                    ..
                }) = ctx.vm.heap.get(arr_id)
                {
                    return Some(Ok(Some(if cursor < elems.len() { 1 } else { 0 })));
                }
            }
            Some(Ok(Some(0)))
        }
        (c, "nextElement") if c.ends_with("Enumeration") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let arr_id = fields.get("elements").copied().unwrap_or(0);
                let cursor = fields.get("cursor").copied().unwrap_or(0) as usize;
                if let Some(DalvikObject::Array {
                    data: ArrayData::Object(elems),
                    ..
                }) = ctx.vm.heap.get(arr_id)
                {
                    if cursor < elems.len() {
                        let elem = elems[cursor];
                        if let Some(DalvikObject::Instance { fields: f2, .. }) =
                            ctx.vm.heap.get_mut(this_id)
                        {
                            f2.insert("cursor".to_string(), (cursor + 1) as u32);
                        }
                        return Some(Ok(Some(elem as u64)));
                    }
                }
            }
            Some(Ok(Some(0)))
        }
        _ => None,
    }
}
