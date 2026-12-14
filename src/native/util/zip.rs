use std::sync::{Arc, Mutex};

use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};

use crate::vm::{ArrayData, DalvikObject, NativeResource};

use super::super::common::{get_file_path, get_file_path_id, to_i8_vec};
use super::super::context::NativeContext;

const MAX_ZIP_ENTRY_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 1_000_000;

fn insert_entry_time(fields: &mut crate::fast_hash::FastHashMap<String, u32>, mod_time_ms: i64) {
    fields.insert("time_low".to_string(), mod_time_ms as u64 as u32);
    fields.insert("time_high".to_string(), ((mod_time_ms as u64) >> 32) as u32);
}

fn zip_closed(ctx: &NativeContext, id: u32) -> bool {
    match ctx.vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("closed").copied().unwrap_or(0) != 0,
        _ => false,
    }
}

fn check_zip_range(off: u32, len: u32, total: usize) -> Result<(usize, usize), String> {
    if (off as i32) < 0 || (len as i32) < 0 || off as i64 + len as i64 > total as i64 {
        return Err("java.lang.IndexOutOfBoundsException".to_string());
    }

    Ok((off as usize, len as usize))
}

fn entry_long(ctx: &NativeContext, id: u32, low_key: &str, high_key: &str) -> u64 {
    match ctx.vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => match fields.get(low_key) {
            Some(&low) => (low as u64) | ((fields.get(high_key).copied().unwrap_or(0) as u64) << 32),
            None => u64::MAX,
        },
        _ => u64::MAX,
    }
}

fn set_entry_long(ctx: &mut NativeContext, id: u32, low_key: &str, high_key: &str, value: u64) {
    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(id) {
        fields.insert(low_key.to_string(), value as u32);
        fields.insert(high_key.to_string(), (value >> 32) as u32);
    }
}

// DOS date/time fields carry no zone; the JDK reads them in the default
// zone. Convert as UTC here so the value is at least the stored wall
// time, never a fabricated zero.
fn dos_to_epoch_millis(dt: zip::DateTime) -> i64 {
    let (y, mo, d) = (dt.year() as i64, dt.month() as i64, dt.day() as i64);
    let days = {
        let y_adj = if mo <= 2 { y - 1 } else { y };
        let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
        let yoe = y_adj - era * 400;
        let mp = (mo + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146097 + doe - 719468
    };
    let secs = days * 86400 + dt.hour() as i64 * 3600 + dt.minute() as i64 * 60 + dt.second() as i64;
    secs * 1000
}

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/util/zip/ZipFile", "<init>") => {
            let this_id = ctx.this();
            let path_str = if ctx.args.len() > 1 {
                let arg = ctx.arg(1);
                ctx.vm
                    .heap
                    .get_string(arg)
                    .map(|s| s.to_string())
                    .or_else(|| get_file_path(ctx.vm, arg))
                    .unwrap_or_default()
            } else {
                String::new()
            };

            match std::fs::metadata(&path_str) {
                Ok(m) if m.is_file() => {}
                Ok(_) => return Some(Err(format!("java.util.zip.ZipException: {}", path_str))),
                Err(e) => return Some(Err(format!("java.io.FileNotFoundException: {} ({})", path_str, e))),
            }

            if ctx.vm.open_zip_archive(&path_str).is_none() {
                return Some(Err(format!("java.util.zip.ZipException: error in opening zip file {}", path_str)));
            }

            let path_id = ctx.vm.heap.alloc_string(&path_str);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("path".to_string(), path_id);
                fields.insert("closed".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/util/zip/ZipFile", "getEntry") => {
            let this_id = ctx.this();
            if zip_closed(ctx, this_id) {
                return Some(Err("java.lang.IllegalStateException: zip file closed".to_string()));
            }

            let name_id = ctx.arg(1);
            let name = ctx.vm.heap.get_string(name_id).unwrap_or("").to_string();
            let clean_name = name.replace('\\', "/");
            let path_str = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let mut found = ctx.vm.zip_entry_meta(&path_str, &clean_name);
            let mut archive_meta: Option<(i64, i32, u64, u64)> = None;

            if found.is_none() {
                if let Some(mut archive) = ctx.vm.open_zip_archive(&path_str) {
                    if let Ok(zf) = archive.by_name(&clean_name) {
                        found = Some((zf.is_dir(), zf.size(), -1));
                        let method = match zf.compression() {
                            zip::CompressionMethod::Stored => 0,
                            zip::CompressionMethod::Deflated => 8,
                            _ => -1,
                        };
                        let time = zf.last_modified().map(dos_to_epoch_millis).unwrap_or(-1);
                        archive_meta = Some((time, method, zf.crc32() as u64, zf.compressed_size()));
                    }
                }
            }

            if let Some((is_dir, size, mod_time_ms)) = found {
                let mut f = crate::fast_hash::FastHashMap::default();
                f.insert("name".to_string(), name_id);
                f.insert("is_dir".to_string(), if is_dir { 1 } else { 0 });
                f.insert("size_low".to_string(), size as u32);
                f.insert("size_high".to_string(), (size >> 32) as u32);
                insert_entry_time(&mut f, mod_time_ms);
                if let Some((time, method, crc, compressed)) = archive_meta {
                    f.insert("time_low".to_string(), time as u32);
                    f.insert("time_high".to_string(), ((time as u64) >> 32) as u32);
                    f.insert("method".to_string(), method as u32);
                    f.insert("crc_low".to_string(), crc as u32);
                    f.insert("crc_high".to_string(), (crc >> 32) as u32);
                    f.insert("csize_low".to_string(), compressed as u32);
                    f.insert("csize_high".to_string(), (compressed >> 32) as u32);
                }

                if let Some(path_id) = get_file_path_id(ctx.vm, this_id) {
                    f.insert("path".to_string(), path_id);
                }

                let entry_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/zip/ZipEntry;"),
                    fields: f.into(),
                });

                return Some(Ok(Some(entry_id as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/util/zip/ZipFile", "getInputStream") => {
            let this_id = ctx.this();
            if zip_closed(ctx, this_id) {
                return Some(Err("java.lang.IllegalStateException: zip file closed".to_string()));
            }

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

            let mut entry_bytes = ctx.vm.read_zip_entry(&path_str, &clean_name);

            if entry_bytes.is_none() {
                if let Some(mut archive) = ctx.vm.open_zip_archive(&path_str) {
                    if let Ok(mut zf) = archive.by_name(&clean_name) {
                        use std::io::Read;
                        let mut bytes = Vec::new();
                        if zf.by_ref().take(MAX_ZIP_ENTRY_BYTES + 1).read_to_end(&mut bytes).is_ok() {
                            if bytes.len() as u64 > MAX_ZIP_ENTRY_BYTES {
                                return Some(Err("java.lang.OutOfMemoryError: zip entry too large".to_string()));
                            }

                            entry_bytes = Some(bytes);
                        }
                    }
                }
            }

            if let Some(bytes) = entry_bytes {
                if bytes.len() as u64 > MAX_ZIP_ENTRY_BYTES {
                    return Some(Err("java.lang.OutOfMemoryError: zip entry too large".to_string()));
                }

                let len = bytes.len();
                let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("B"),
                    data: ArrayData::Byte(to_i8_vec(&bytes)),
                });

                let mut stream_fields = crate::fast_hash::FastHashMap::default();
                stream_fields.insert("buf".to_string(), arr_id);
                stream_fields.insert("pos".to_string(), 0);
                stream_fields.insert("count".to_string(), len as u32);

                let stream_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/io/ByteArrayInputStream;"),
                    fields: stream_fields.into(),
                });

                return Some(Ok(Some(stream_id as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/util/zip/ZipFile", "entries") => {
            let this_id = ctx.this();
            if zip_closed(ctx, this_id) {
                return Some(Err("java.lang.IllegalStateException: zip file closed".to_string()));
            }

            let path_str = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let mut entry_ids = Vec::new();

            if let Some(names) = ctx.vm.zip_names(&path_str) {
                if names.len() > MAX_ZIP_ENTRIES {
                    return Some(Err("java.util.zip.ZipException: too many entries".to_string()));
                }

                entry_ids.reserve(names.len());
                let path_id = get_file_path_id(ctx.vm, this_id).unwrap_or(0);
                for name in &names {
                    let is_dir = name.ends_with('/');
                    let name_id = ctx.vm.heap.alloc_string(name);
                    let mut f = crate::fast_hash::FastHashMap::default();
                    f.insert("name".to_string(), name_id);
                    f.insert("is_dir".to_string(), if is_dir { 1 } else { 0 });
                    f.insert("path".to_string(), path_id);
                    if let Some((_, size, mod_time_ms)) = ctx.vm.zip_entry_meta(&path_str, name) {
                        f.insert("size_low".to_string(), size as u32);
                        f.insert("size_high".to_string(), (size >> 32) as u32);
                        insert_entry_time(&mut f, mod_time_ms);
                    }

                    let entry_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                        class_name: crate::vm::intern_class_name("Ljava/util/zip/ZipEntry;"),
                        fields: f.into(),
                    });

                    entry_ids.push(entry_id);
                }
            } else if let Some(archive) = ctx.vm.open_zip_archive(&path_str) {
                let len = archive.len();
                if len > MAX_ZIP_ENTRIES {
                    return Some(Err("java.util.zip.ZipException: too many entries".to_string()));
                }

                entry_ids.reserve(len);
                let path_id = get_file_path_id(ctx.vm, this_id).unwrap_or(0);

                for name in archive.file_names() {
                    let name = match name {
                        Ok(name) => name,
                        Err(e) => return Some(Err(format!("java.util.zip.ZipException: {e}"))),
                    };
                    let is_dir = name.ends_with('/');
                    let name_id = ctx.vm.heap.alloc_string(&name);
                    let mut f = crate::fast_hash::FastHashMap::default();
                    f.insert("name".to_string(), name_id);
                    f.insert("is_dir".to_string(), if is_dir { 1 } else { 0 });
                    f.insert("path".to_string(), path_id);

                    let entry_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                        class_name: crate::vm::intern_class_name("Ljava/util/zip/ZipEntry;"),
                        fields: f.into(),
                    });

                    entry_ids.push(entry_id);
                }
            }

            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/util/zip/ZipEntry;"),
                data: ArrayData::Object(entry_ids),
            });

            let mut enum_fields = crate::fast_hash::FastHashMap::default();
            enum_fields.insert("elements".to_string(), arr_id);
            enum_fields.insert("cursor".to_string(), 0);

            let enum_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/zip/ZipFile$ZipFileEnumeration;"),
                fields: enum_fields.into(),
            });

            Some(Ok(Some(enum_id as u64)))
        }

        ("java/util/zip/ZipFile", "size") => {
            let this_id = ctx.this();
            if zip_closed(ctx, this_id) {
                return Some(Err("java.lang.IllegalStateException: zip file closed".to_string()));
            }

            let path_str = get_file_path(ctx.vm, this_id).unwrap_or_default();
            if let Some(len) = ctx.vm.zip_len(&path_str) {
                return Some(Ok(Some(len as u64)));
            }

            if let Some(archive) = ctx.vm.open_zip_archive(&path_str) {
                return Some(Ok(Some(archive.len() as u64)));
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

        ("java/util/zip/ZipFile", "close") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("closed".to_string(), 1);
            }

            Some(Ok(None))
        }

        ("java/util/zip/ZipEntry", "<init>") => {
            let this_id = ctx.this();
            let arg_id = ctx.arg(1);
            if arg_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let copied: Option<Vec<(String, u32)>> = match ctx.vm.heap.get(arg_id) {
                Some(DalvikObject::Instance { class_name, fields }) if class_name.contains("ZipEntry") => Some(fields.named_entry_refs().into_iter().map(|(k, v)| (k.to_string(), v)).collect()),
                _ => None,
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                match copied {
                    Some(entries) => {
                        for (name, value) in entries {
                            fields.insert(name, value);
                        }
                    }
                    None => {
                        fields.insert("name".to_string(), arg_id);
                    }
                }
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

        ("java/util/zip/ZipEntry", "getTime") => {
            Some(Ok(Some(entry_long(ctx, ctx.this(), "time_low", "time_high"))))
        }

        ("java/util/zip/ZipEntry", "setTime") => {
            let value = ctx.arg_u64(1);
            set_entry_long(ctx, ctx.this(), "time_low", "time_high", value);
            Some(Ok(None))
        }

        ("java/util/zip/ZipEntry", "getMethod") => {
            let this_id = ctx.this();
            match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    Some(Ok(Some(fields.get("method").copied().unwrap_or(u32::MAX) as u64)))
                }
                _ => Some(Ok(Some(u64::MAX))),
            }
        }

        ("java/util/zip/ZipEntry", "setMethod") => {
            let method = ctx.arg_i32(1);
            if method != 0 && method != 8 {
                return Some(Err("java.lang.IllegalArgumentException: invalid compression method".to_string()));
            }
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("method".to_string(), method as u32);
            }
            Some(Ok(None))
        }

        ("java/util/zip/ZipEntry", "getCrc") => {
            Some(Ok(Some(entry_long(ctx, ctx.this(), "crc_low", "crc_high"))))
        }

        ("java/util/zip/ZipEntry", "setCrc") => {
            let value = ctx.arg_u64(1) as i64;
            if value < 0 || value > 0xffff_ffff {
                return Some(Err("java.lang.IllegalArgumentException: invalid entry CRC-32".to_string()));
            }
            set_entry_long(ctx, ctx.this(), "crc_low", "crc_high", value as u64);
            Some(Ok(None))
        }

        ("java/util/zip/ZipEntry", "setSize") => {
            let value = ctx.arg_u64(1) as i64;
            if value < 0 {
                return Some(Err("java.lang.IllegalArgumentException: invalid entry size".to_string()));
            }
            set_entry_long(ctx, ctx.this(), "size_low", "size_high", value as u64);
            Some(Ok(None))
        }

        ("java/util/zip/ZipEntry", "getCompressedSize") => {
            Some(Ok(Some(entry_long(ctx, ctx.this(), "csize_low", "csize_high"))))
        }

        ("java/util/zip/ZipEntry", "setCompressedSize") => {
            let value = ctx.arg_u64(1) as i64;
            if value < 0 {
                return Some(Err("java.lang.IllegalArgumentException: invalid entry compressed size".to_string()));
            }
            set_entry_long(ctx, ctx.this(), "csize_low", "csize_high", value as u64);
            Some(Ok(None))
        }

        ("java/util/zip/ZipEntry", "getComment") => {
            let this_id = ctx.this();
            match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    Some(Ok(Some(fields.get("comment").copied().unwrap_or(0) as u64)))
                }
                _ => Some(Ok(Some(0))),
            }
        }

        ("java/util/zip/ZipEntry", "setComment") => {
            let this_id = ctx.this();
            let comment_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("comment".to_string(), comment_id);
            }
            Some(Ok(None))
        }

        ("java/util/zip/ZipEntry", "getExtra") => {
            let this_id = ctx.this();
            match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    Some(Ok(Some(fields.get("extra").copied().unwrap_or(0) as u64)))
                }
                _ => Some(Ok(Some(0))),
            }
        }

        ("java/util/zip/ZipEntry", "setExtra") => {
            let this_id = ctx.this();
            let extra_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("extra".to_string(), extra_id);
            }
            Some(Ok(None))
        }

        ("java/util/zip/ZipEntry", "toString") => {
            let this_id = ctx.this();
            let name_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("name").copied().unwrap_or(0),
                _ => 0,
            };
            Some(Ok(Some(name_id as u64)))
        }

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

        ("java/util/zip/CRC32", "<init>") => {
            let this_id = ctx.this();
            let native_res = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::Crc32(crc32fast::Hasher::new())));
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("native".to_string(), native_res);
            }

            Some(Ok(None))
        }

        ("java/util/zip/CRC32", "update") => {
            let this_id = ctx.this();
            let native_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("native").copied().unwrap_or(0)
            } else { 0 };

            let bytes_to_add: Vec<u8> = if ctx.args.len() == 2 {
                let arg = ctx.arg(1);
                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(arg) {
                    b.iter().map(|&x| x as u8).collect()
                } else {
                    vec![(arg & 0xff) as u8]
                }
            } else if ctx.args.len() >= 4 {
                let arr_id = ctx.arg(1);
                let off = ctx.arg(2) as usize;
                let len = ctx.arg(3) as usize;

                let total = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };

                let (off, len) = match check_zip_range(off as u32, len as u32, total) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };

                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(arr_id) {
                    b[off..off + len].iter().map(|&x| x as u8).collect()
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };

            if let Some(DalvikObject::Native(NativeResource::Crc32(hasher))) = ctx.vm.heap.get_mut(native_id) {
                hasher.update(&bytes_to_add);
            }

            Some(Ok(None))
        }

        ("java/util/zip/CRC32", "getValue") => {
            let this_id = ctx.this();
            let native_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("native").copied().unwrap_or(0)
            } else { 0 };

            let val = if let Some(DalvikObject::Native(NativeResource::Crc32(hasher))) = ctx.vm.heap.get(native_id) {
                hasher.clone().finalize() as u64
            } else { 0 };

            Some(Ok(Some(val)))
        }

        ("java/util/zip/CRC32", "reset") => {
            let this_id = ctx.this();
            let native_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("native").copied().unwrap_or(0)
            } else { 0 };

            if let Some(DalvikObject::Native(NativeResource::Crc32(hasher))) = ctx.vm.heap.get_mut(native_id) {
                *hasher = crc32fast::Hasher::new();
            }

            Some(Ok(None))
        }

        ("java/util/zip/Adler32", "<init>") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("a".to_string(), 1);
                fields.insert("b".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/util/zip/Adler32", "update") => {
            let this_id = ctx.this();
            let bytes_to_add: Vec<u8> = if ctx.args.len() == 2 {
                let arg = ctx.arg(1);
                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(arg) {
                    b.iter().map(|&x| x as u8).collect()
                } else {
                    vec![(arg & 0xff) as u8]
                }
            } else if ctx.args.len() >= 4 {
                let arr_id = ctx.arg(1);
                let off = ctx.arg(2) as usize;
                let len = ctx.arg(3) as usize;

                let total = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };

                let (off, len) = match check_zip_range(off as u32, len as u32, total) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };

                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(arr_id) {
                    b[off..off + len].iter().map(|&x| x as u8).collect()
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let a = fields.get("a").copied().unwrap_or(1);
                let b = fields.get("b").copied().unwrap_or(0);
                let (a, b) = crate::dex::adler32_update(a, b, &bytes_to_add);

                fields.insert("a".to_string(), a);
                fields.insert("b".to_string(), b);
            }

            Some(Ok(None))
        }

        ("java/util/zip/Adler32", "getValue") => {
            let this_id = ctx.this();
            let (a, b) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get("a").copied().unwrap_or(1), fields.get("b").copied().unwrap_or(0))
            } else {
                (1, 0)
            };

            let val = ((b as u64) << 16) | (a as u64);

            Some(Ok(Some(val)))
        }

        ("java/util/zip/Adler32", "reset") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("a".to_string(), 1);
                fields.insert("b".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/util/zip/Deflater", "<init>") => {
            let this_id = ctx.this();
            let level = if ctx.args.len() >= 2 { ctx.arg_i32(1) } else { -1 };
            let nowrap = if ctx.args.len() >= 3 { ctx.arg(2) != 0 } else { false };
            let zlib_header = !nowrap;
            let compression = if level < 0 {
                Compression::default()
            } else {
                Compression::new((level.clamp(0, 9)) as u32)
            };

            let comp = Compress::new(compression, zlib_header);
            let native_id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::Deflater(Arc::new(Mutex::new(comp)))));

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("native".to_string(), native_id);
                fields.insert("finished".to_string(), 0);
                fields.insert("finish".to_string(), 0);
                fields.insert("in_off".to_string(), 0);
                fields.insert("in_len".to_string(), 0);
                fields.insert("input".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/util/zip/Deflater", "setInput") => {
            let this_id = ctx.this();
            let arr_id = ctx.arg(1);
            let (off, len) = if ctx.args.len() >= 4 {
                (ctx.arg(2), ctx.arg(3))
            } else {
                let l = ctx.vm.heap.get(arr_id).map(|o| match o {
                    DalvikObject::Array { data, .. } => data.len() as u32,
                    _ => 0,
                }).unwrap_or(0);

                (0, l)
            };

            let total = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let (off_usize, len_usize) = match check_zip_range(off, len, total) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("input".to_string(), arr_id);
                fields.insert("in_off".to_string(), off_usize as u32);
                fields.insert("in_len".to_string(), (off_usize + len_usize) as u32);
            }

            Some(Ok(None))
        }

        ("java/util/zip/Deflater", "finish") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("finish".to_string(), 1);
            }

            Some(Ok(None))
        }

        ("java/util/zip/Deflater", "finished") => {
            let this_id = ctx.this();
            let finished = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("finished").copied().unwrap_or(0)
            } else { 0 };

            Some(Ok(Some(finished as u64)))
        }

        ("java/util/zip/Deflater", "needsInput") => {
            let this_id = ctx.this();
            let needs = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let in_off = fields.get("in_off").copied().unwrap_or(0);
                let in_len = fields.get("in_len").copied().unwrap_or(0);
                let finished = fields.get("finished").copied().unwrap_or(0);

                if in_off >= in_len && finished == 0 { 1 } else { 0 }
            } else { 1 };

            Some(Ok(Some(needs as u64)))
        }

        ("java/util/zip/Deflater", "deflate") => {
            let this_id = ctx.this();
            let out_arr_id = ctx.arg(1);
            let (out_off, out_len) = if ctx.args.len() >= 4 {
                (ctx.arg(2) as usize, ctx.arg(3) as usize)
            } else {
                let l = ctx.vm.heap.get(out_arr_id).map(|o| match o {
                    DalvikObject::Array { data, .. } => data.len(),
                    _ => 0,
                }).unwrap_or(0);

                (0, l)
            };

            let out_total = match ctx.vm.heap.get(out_arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let (out_off, out_len) = match check_zip_range(out_off as u32, out_len as u32, out_total) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            let (native_id, in_arr_id, in_off, in_len, finish, finished) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (
                    fields.get("native").copied().unwrap_or(0),
                    fields.get("input").copied().unwrap_or(0),
                    fields.get("in_off").copied().unwrap_or(0) as usize,
                    fields.get("in_len").copied().unwrap_or(0) as usize,
                    fields.get("finish").copied().unwrap_or(0) != 0,
                    fields.get("finished").copied().unwrap_or(0) != 0,
                )
            } else {
                return Some(Ok(Some(0)));
            };

            if finished {
                return Some(Ok(Some(0)));
            }

            let compressor_arc = if let Some(DalvikObject::Native(NativeResource::Deflater(arc))) = ctx.vm.heap.get(native_id) {
                Arc::clone(arc)
            } else {
                return Some(Ok(Some(0)));
            };

            let input_bytes = if in_arr_id != 0 && in_off < in_len {
                match ctx.vm.heap.get(in_arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        let end = in_len.min(b.len());
                        let start = in_off.min(end);
                        b[start..end].iter().map(|&x| x as u8).collect::<Vec<u8>>()
                    }
                    _ => Vec::new(),
                }
            } else {
                Vec::new()
            };

            let flush_mode = if finish {
                FlushCompress::Finish
            } else if ctx.args.len() >= 5 && (ctx.arg(4) == 2 || ctx.arg(4) == 3) {
                FlushCompress::Sync
            } else {
                FlushCompress::None
            };

            let mut comp = compressor_arc.lock().unwrap();
            let in_before = comp.total_in();
            let out_before = comp.total_out();

            let is_stream_end;
            if let Some(DalvikObject::Array { data: ArrayData::Byte(out_vec), .. }) = ctx.vm.heap.get_mut(out_arr_id) {
                let out_end = (out_off + out_len).min(out_vec.len());
                if out_off < out_vec.len() {
                    // SAFETY: i8 and u8 have the same size, alignment, and valid bit patterns; out_vec is exclusively borrowed from the heap and the length is unchanged.
                    let out_u8: &mut [u8] = unsafe { std::slice::from_raw_parts_mut(out_vec.as_mut_ptr() as *mut u8, out_vec.len()) };
                    let dest = &mut out_u8[out_off..out_end];
                    let status = comp.compress(&input_bytes, dest, flush_mode);
                    is_stream_end = matches!(status, Ok(Status::StreamEnd));
                } else {
                    is_stream_end = false;
                }
            } else {
                is_stream_end = false;
            }

            let bytes_consumed = (comp.total_in() - in_before) as usize;
            let bytes_written = (comp.total_out() - out_before) as usize;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("in_off".to_string(), (in_off + bytes_consumed) as u32);
                if is_stream_end {
                    fields.insert("finished".to_string(), 1);
                }
            }

            Some(Ok(Some(bytes_written as u64)))
        }

        ("java/util/zip/Deflater", "reset") => {
            let this_id = ctx.this();
            let native_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("native").copied().unwrap_or(0)
            } else { 0 };

            if let Some(DalvikObject::Native(NativeResource::Deflater(arc))) = ctx.vm.heap.get(native_id) {
                arc.lock().unwrap().reset();
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("in_off".to_string(), 0);
                fields.insert("in_len".to_string(), 0);
                fields.insert("finish".to_string(), 0);
                fields.insert("finished".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/util/zip/Deflater", "end") => {
            let this_id = ctx.this();
            let native_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("native").copied().unwrap_or(0)
            } else { 0 };

            if let Some(DalvikObject::Native(NativeResource::Deflater(arc))) = ctx.vm.heap.get(native_id) {
                arc.lock().unwrap().reset();
            }

            Some(Ok(None))
        }

        ("java/util/zip/Deflater", "getBytesRead") => {
            let this_id = ctx.this();
            let native_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("native").copied().unwrap_or(0)
            } else { 0 };

            let r = if let Some(DalvikObject::Native(NativeResource::Deflater(arc))) = ctx.vm.heap.get(native_id) {
                arc.lock().unwrap().total_in()
            } else { 0 };

            Some(Ok(Some(r)))
        }

        ("java/util/zip/Deflater", "getBytesWritten") => {
            let this_id = ctx.this();
            let native_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("native").copied().unwrap_or(0)
            } else { 0 };

            let w = if let Some(DalvikObject::Native(NativeResource::Deflater(arc))) = ctx.vm.heap.get(native_id) {
                arc.lock().unwrap().total_out()
            } else { 0 };

            Some(Ok(Some(w)))
        }

        ("java/util/zip/Deflater", "getTotalIn") => {
            let this_id = ctx.this();
            let native_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("native").copied().unwrap_or(0)
            } else { 0 };

            let r = if let Some(DalvikObject::Native(NativeResource::Deflater(arc))) = ctx.vm.heap.get(native_id) {
                (arc.lock().unwrap().total_in() & 0xffffffff) as u32
            } else { 0 };

            Some(Ok(Some(r as u64)))
        }

        ("java/util/zip/Deflater", "getTotalOut") => {
            let this_id = ctx.this();
            let native_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("native").copied().unwrap_or(0)
            } else { 0 };

            let w = if let Some(DalvikObject::Native(NativeResource::Deflater(arc))) = ctx.vm.heap.get(native_id) {
                (arc.lock().unwrap().total_out() & 0xffffffff) as u32
            } else { 0 };

            Some(Ok(Some(w as u64)))
        }

        ("java/util/zip/Inflater", "<init>") => {
            let this_id = ctx.this();
            let nowrap = if ctx.args.len() >= 2 { ctx.arg(1) != 0 } else { false };
            let zlib_header = !nowrap;
            let decomp = Decompress::new(zlib_header);
            let native_id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::Inflater(Arc::new(Mutex::new(decomp)))));

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("native".to_string(), native_id);
                fields.insert("finished".to_string(), 0);
                fields.insert("in_off".to_string(), 0);
                fields.insert("in_len".to_string(), 0);
                fields.insert("input".to_string(), 0);
                fields.insert("nowrap".to_string(), if nowrap { 1 } else { 0 });
            }

            Some(Ok(None))
        }

        ("java/util/zip/Inflater", "setInput") => {
            let this_id = ctx.this();
            let arr_id = ctx.arg(1);
            let (off, len) = if ctx.args.len() >= 4 {
                (ctx.arg(2), ctx.arg(3))
            } else {
                let l = ctx.vm.heap.get(arr_id).map(|o| match o {
                    DalvikObject::Array { data, .. } => data.len() as u32,
                    _ => 0,
                }).unwrap_or(0);

                (0, l)
            };

            let total = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let (off_usize, len_usize) = match check_zip_range(off, len, total) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("input".to_string(), arr_id);
                fields.insert("in_off".to_string(), off_usize as u32);
                fields.insert("in_len".to_string(), (off_usize + len_usize) as u32);
            }

            Some(Ok(None))
        }

        ("java/util/zip/Inflater", "finished") => {
            let this_id = ctx.this();
            let finished = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("finished").copied().unwrap_or(0)
            } else { 0 };

            Some(Ok(Some(finished as u64)))
        }

        ("java/util/zip/Inflater", "needsInput") => {
            let this_id = ctx.this();
            let needs = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let in_off = fields.get("in_off").copied().unwrap_or(0);
                let in_len = fields.get("in_len").copied().unwrap_or(0);
                let finished = fields.get("finished").copied().unwrap_or(0);

                if in_off >= in_len && finished == 0 { 1 } else { 0 }
            } else { 1 };

            Some(Ok(Some(needs as u64)))
        }

        ("java/util/zip/Inflater", "inflate") => {
            let this_id = ctx.this();
            let out_arr_id = ctx.arg(1);
            let (out_off, out_len) = if ctx.args.len() >= 4 {
                (ctx.arg(2) as usize, ctx.arg(3) as usize)
            } else {
                let l = ctx.vm.heap.get(out_arr_id).map(|o| match o {
                    DalvikObject::Array { data, .. } => data.len(),
                    _ => 0,
                }).unwrap_or(0);

                (0, l)
            };

            let out_total = match ctx.vm.heap.get(out_arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let (out_off, out_len) = match check_zip_range(out_off as u32, out_len as u32, out_total) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            let (native_id, in_arr_id, in_off, in_len, finished) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (
                    fields.get("native").copied().unwrap_or(0),
                    fields.get("input").copied().unwrap_or(0),
                    fields.get("in_off").copied().unwrap_or(0) as usize,
                    fields.get("in_len").copied().unwrap_or(0) as usize,
                    fields.get("finished").copied().unwrap_or(0) != 0,
                )
            } else {
                return Some(Ok(Some(0)));
            };

            if finished {
                return Some(Ok(Some(0)));
            }

            let decompressor_arc = if let Some(DalvikObject::Native(NativeResource::Inflater(arc))) = ctx.vm.heap.get(native_id) {
                Arc::clone(arc)
            } else {
                return Some(Ok(Some(0)));
            };

            let input_bytes = if in_arr_id != 0 && in_off < in_len {
                match ctx.vm.heap.get(in_arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        let end = in_len.min(b.len());
                        let start = in_off.min(end);
                        b[start..end].iter().map(|&x| x as u8).collect::<Vec<u8>>()
                    }
                    _ => Vec::new(),
                }
            } else {
                Vec::new()
            };

            let mut decomp = decompressor_arc.lock().unwrap();
            let in_before = decomp.total_in();
            let out_before = decomp.total_out();

            let is_stream_end;
            if let Some(DalvikObject::Array { data: ArrayData::Byte(out_vec), .. }) = ctx.vm.heap.get_mut(out_arr_id) {
                let out_end = (out_off + out_len).min(out_vec.len());
                if out_off < out_vec.len() {
                    // SAFETY: i8 and u8 have the same size, alignment, and valid bit patterns; out_vec is exclusively borrowed from the heap and the length is unchanged.
                    let out_u8: &mut [u8] = unsafe { std::slice::from_raw_parts_mut(out_vec.as_mut_ptr() as *mut u8, out_vec.len()) };
                    let dest = &mut out_u8[out_off..out_end];
                    let status = decomp.decompress(&input_bytes, dest, FlushDecompress::None);
                    is_stream_end = matches!(status, Ok(Status::StreamEnd));
                } else {
                    is_stream_end = false;
                }
            } else {
                is_stream_end = false;
            }

            let bytes_consumed = (decomp.total_in() - in_before) as usize;
            let bytes_written = (decomp.total_out() - out_before) as usize;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("in_off".to_string(), (in_off + bytes_consumed) as u32);
                if is_stream_end {
                    fields.insert("finished".to_string(), 1);
                }
            }

            Some(Ok(Some(bytes_written as u64)))
        }

        ("java/util/zip/Inflater", "reset") => {
            let this_id = ctx.this();
            let (native_id, nowrap) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (
                    fields.get("native").copied().unwrap_or(0),
                    fields.get("nowrap").copied().unwrap_or(0) != 0,
                )
            } else { (0, false) };

            if let Some(DalvikObject::Native(NativeResource::Inflater(arc))) = ctx.vm.heap.get(native_id) {
                arc.lock().unwrap().reset(!nowrap);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("in_off".to_string(), 0);
                fields.insert("in_len".to_string(), 0);
                fields.insert("finished".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/util/zip/Inflater", "end") => {
            let this_id = ctx.this();
            let (native_id, nowrap) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (
                    fields.get("native").copied().unwrap_or(0),
                    fields.get("nowrap").copied().unwrap_or(0) != 0,
                )
            } else { (0, false) };

            if let Some(DalvikObject::Native(NativeResource::Inflater(arc))) = ctx.vm.heap.get(native_id) {
                arc.lock().unwrap().reset(!nowrap);
            }

            Some(Ok(None))
        }

        ("java/util/zip/Inflater", "getBytesRead") => {
            let this_id = ctx.this();
            let native_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("native").copied().unwrap_or(0)
            } else { 0 };

            let r = if let Some(DalvikObject::Native(NativeResource::Inflater(arc))) = ctx.vm.heap.get(native_id) {
                arc.lock().unwrap().total_in()
            } else { 0 };

            Some(Ok(Some(r)))
        }

        ("java/util/zip/Inflater", "getBytesWritten") => {
            let this_id = ctx.this();
            let native_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("native").copied().unwrap_or(0)
            } else { 0 };

            let w = if let Some(DalvikObject::Native(NativeResource::Inflater(arc))) = ctx.vm.heap.get(native_id) {
                arc.lock().unwrap().total_out()
            } else { 0 };

            Some(Ok(Some(w)))
        }

        ("java/util/zip/Inflater", "getTotalIn") => {
            let this_id = ctx.this();
            let native_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("native").copied().unwrap_or(0)
            } else { 0 };

            let r = if let Some(DalvikObject::Native(NativeResource::Inflater(arc))) = ctx.vm.heap.get(native_id) {
                (arc.lock().unwrap().total_in() & 0xffffffff) as u32
            } else { 0 };

            Some(Ok(Some(r as u64)))
        }

        ("java/util/zip/Inflater", "getTotalOut") => {
            let this_id = ctx.this();
            let native_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("native").copied().unwrap_or(0)
            } else { 0 };

            let w = if let Some(DalvikObject::Native(NativeResource::Inflater(arc))) = ctx.vm.heap.get(native_id) {
                (arc.lock().unwrap().total_out() & 0xffffffff) as u32
            } else { 0 };

            Some(Ok(Some(w as u64)))
        }

        _ => None,
    }
}
