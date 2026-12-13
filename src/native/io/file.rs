use std::path::Path;

use crate::vm::{ArrayData, DalvikObject};
use super::super::common::{get_file_path, to_i8_vec};
use super::super::context::NativeContext;

const MAX_SLURP_BYTES: u64 = 512 * 1024 * 1024;

fn field_u32(ctx: &NativeContext, id: u32, name: &str) -> u32 {
    match ctx.vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(name).copied().unwrap_or(0),
        _ => 0,
    }
}

fn set_field(ctx: &mut NativeContext, id: u32, name: &str, value: u32) {
    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(id) {
        fields.insert(name.to_string(), value);
    }
}

fn check_range(off: i32, len: i32, total: usize) -> Result<(usize, usize), String> {
    if off < 0 || len < 0 || off as i64 + len as i64 > total as i64 {
        return Err("java.lang.IndexOutOfBoundsException".to_string());
    }

    Ok((off as usize, len as usize))
}

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/io/RandomAccessFile", "<init>") => {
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

            let mode = if ctx.args.len() > 2 {
                ctx.vm.heap.get_string(ctx.args[2]).unwrap_or("r").to_string()
            } else {
                "r".to_string()
            };

            if !matches!(mode.as_str(), "r" | "rw" | "rws" | "rwd") {
                return Some(Err("java.lang.IllegalArgumentException: Illegal mode".to_string()));
            }

            let path_id = ctx.vm.heap.alloc_string(&path_str);
            let mode_id = ctx.vm.heap.alloc_string(&mode);
            let is_write = mode.contains('w');

            match std::fs::OpenOptions::new().read(true).write(is_write).create(is_write).open(&path_str) {
                Ok(file) => {
                    ctx.vm.open_files.insert(this_id, file);
                }
                Err(e) => return Some(Err(format!("java.io.FileNotFoundException: {} ({})", path_str, e))),
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("path".to_string(), path_id);
                fields.insert("mode".to_string(), mode_id);
                fields.insert("pos".to_string(), 0);
                fields.insert("pos_hi".to_string(), 0);
                fields.insert("closed".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/RandomAccessFile", "getChannel") => {
            let this_id = ctx.this();
            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("raf".to_string(), this_id);

            let chan_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/channels/FileChannel;"),
                fields: fields.into(),
            });

            Some(Ok(Some(chan_id as u64)))
        }

        ("java/io/RandomAccessFile", "length") => {
            let this_id = ctx.this();
            let len = match ctx.vm.heap.get(this_id) {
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

        ("java/io/RandomAccessFile", "seek") => {
            let this_id = ctx.this();
            if field_u32(ctx, this_id, "closed") != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let pos = ctx.arg_u64(1);
            if (pos as i64) < 0 {
                return Some(Err("java.io.IOException: Negative seek offset".to_string()));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("pos".to_string(), (pos & 0xffffffff) as u32);
                fields.insert("pos_hi".to_string(), (pos >> 32) as u32);
            }

            Some(Ok(None))
        }

        ("java/io/RandomAccessFile", "getFilePointer") => {
            let this_id = ctx.this();
            let pos = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get("pos").copied().unwrap_or(0) as u64;
                    let high = fields.get("pos_hi").copied().unwrap_or(0) as u64;

                    low | (high << 32)
                }
                _ => 0,
            };

            Some(Ok(Some(pos)))
        }

        ("java/io/RandomAccessFile", "close") => {
            let this_id = ctx.this();
            ctx.vm.open_files.remove(&this_id);
            set_field(ctx, this_id, "closed", 1);
            Some(Ok(None))
        }

        ("java/io/RandomAccessFile", "setLength") => {
            let this_id = ctx.this();
            let new_len = ctx.arg_u64(1);
            let path_opt = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("path").and_then(|&pid| ctx.vm.heap.get_string(pid)).map(|s| s.to_string())
            } else {
                None
            };

            let _ = path_opt;
            if field_u32(ctx, this_id, "closed") != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            if (new_len as i64) < 0 {
                return Some(Err("java.lang.IllegalArgumentException: Negative length".to_string()));
            }

            match ctx.vm.open_files.get_mut(&this_id) {
                Some(file) => {
                    if let Err(e) = file.set_len(new_len) {
                        return Some(Err(format!("java.io.IOException: {}", e)));
                    }
                }
                None => return Some(Err("java.io.IOException: Stream closed".to_string())),
            }

            Some(Ok(None))
        }

        ("java/io/RandomAccessFile", "write") => {
            let this_id = ctx.this();
            if field_u32(ctx, this_id, "closed") != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let mode_id = field_u32(ctx, this_id, "mode");
            let writable = ctx.vm.heap.get_string(mode_id).map(|m| m.contains('w')).unwrap_or(false);
            if !writable {
                return Some(Err("java.io.IOException: Bad file descriptor".to_string()));
            }

            let pos = field_u32(ctx, this_id, "pos") as u64 | ((field_u32(ctx, this_id, "pos_hi") as u64) << 32);
            if ctx.args.len() == 2 && ctx.shorty == "VI" {
                let byte = ctx.arg(1) as u8;
                use std::io::{Seek, Write};
                match ctx.vm.open_files.get_mut(&this_id) {
                    Some(file) => {
                        if let Err(e) = file.seek(std::io::SeekFrom::Start(pos)).and_then(|_| file.write_all(&[byte])) {
                            return Some(Err(format!("java.io.IOException: {}", e)));
                        }
                    }
                    None => return Some(Err("java.io.IOException: Stream closed".to_string())),
                }

                set_field(ctx, this_id, "pos", ((pos + 1) & 0xffffffff) as u32);
                set_field(ctx, this_id, "pos_hi", ((pos + 1) >> 32) as u32);
                return Some(Ok(None));
            }

            let bytes_id = ctx.arg(1);
            let total = match ctx.vm.heap.get(bytes_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let (off, len) = if ctx.args.len() > 3 {
                match check_range(ctx.arg(2) as i32, ctx.arg(3) as i32, total) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                (0, total)
            };

            let slice: Vec<u8> = match ctx.vm.heap.get(bytes_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b[off..off + len].iter().map(|&x| x as u8).collect(),
                _ => Vec::new(),
            };

            use std::io::{Seek, Write};
            match ctx.vm.open_files.get_mut(&this_id) {
                Some(file) => {
                    if let Err(e) = file.seek(std::io::SeekFrom::Start(pos)).and_then(|_| file.write_all(&slice)) {
                        return Some(Err(format!("java.io.IOException: {}", e)));
                    }
                }
                None => return Some(Err("java.io.IOException: Stream closed".to_string())),
            }

            let new_pos = pos + len as u64;
            set_field(ctx, this_id, "pos", (new_pos & 0xffffffff) as u32);
            set_field(ctx, this_id, "pos_hi", (new_pos >> 32) as u32);
            Some(Ok(None))
        }

        ("java/io/RandomAccessFile", "read") => {
            let this_id = ctx.this();
            if field_u32(ctx, this_id, "closed") != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let pos = field_u32(ctx, this_id, "pos") as u64 | ((field_u32(ctx, this_id, "pos_hi") as u64) << 32);

            use std::io::{Read, Seek};
            if ctx.shorty == "I" {
                let mut buf = [0u8; 1];
                let n = match ctx.vm.open_files.get_mut(&this_id) {
                    Some(file) => match file.seek(std::io::SeekFrom::Start(pos)).and_then(|_| file.read(&mut buf)) {
                        Ok(n) => n,
                        Err(e) => return Some(Err(format!("java.io.IOException: {}", e))),
                    },
                    None => return Some(Err("java.io.IOException: Stream closed".to_string())),
                };

                if n == 0 {
                    return Some(Ok(Some(0xffffffff)));
                }

                set_field(ctx, this_id, "pos", ((pos + 1) & 0xffffffff) as u32);
                set_field(ctx, this_id, "pos_hi", ((pos + 1) >> 32) as u32);
                return Some(Ok(Some(buf[0] as u64)));
            }

            let bytes_id = ctx.arg(1);
            let total = match ctx.vm.heap.get(bytes_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let (off, len) = if ctx.args.len() > 3 {
                match check_range(ctx.arg(2) as i32, ctx.arg(3) as i32, total) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                (0, total)
            };

            if len == 0 {
                return Some(Ok(Some(0)));
            }

            let mut buf = vec![0u8; len];
            let n = match ctx.vm.open_files.get_mut(&this_id) {
                Some(file) => match file.seek(std::io::SeekFrom::Start(pos)).and_then(|_| file.read(&mut buf)) {
                    Ok(n) => n,
                    Err(e) => return Some(Err(format!("java.io.IOException: {}", e))),
                },
                None => return Some(Err("java.io.IOException: Stream closed".to_string())),
            };

            if n == 0 {
                return Some(Ok(Some(0xffffffff)));
            }

            if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(bytes_id) {
                for i in 0..n {
                    b[off + i] = buf[i] as i8;
                }
            }

            let new_pos = pos + n as u64;
            set_field(ctx, this_id, "pos", (new_pos & 0xffffffff) as u32);
            set_field(ctx, this_id, "pos_hi", (new_pos >> 32) as u32);
            Some(Ok(Some(n as u64)))
        }

        ("java/io/FileInputStream", "<init>") => {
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

            let slurp = std::fs::File::open(&path_str).and_then(|f| {
                use std::io::Read;
                let mut bytes = Vec::new();
                f.take(MAX_SLURP_BYTES + 1).read_to_end(&mut bytes).map(|_| bytes)
            });

            if let Ok(bytes) = slurp {
                if bytes.len() as u64 > MAX_SLURP_BYTES {
                    return Some(Err("java.lang.OutOfMemoryError: file too large".to_string()));
                }

                let len = bytes.len();
                let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("B"),
                    data: ArrayData::Byte(to_i8_vec(&bytes)),
                });

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("buf".to_string(), arr_id);
                    fields.insert("pos".to_string(), 0);
                    fields.insert("count".to_string(), len as u32);
                    fields.insert("closed".to_string(), 0);
                }
            } else {
                return Some(Err(format!("java.io.FileNotFoundException: {}", path_str)));
            }

            Some(Ok(None))
        }

        ("java/io/FileOutputStream", "<init>") => {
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

            let append = ctx.arg(2) != 0;
            let path_id = ctx.vm.heap.alloc_string(&path_str);

            let opened = std::fs::OpenOptions::new().write(true).create(true).append(append).truncate(!append).open(&path_str);
            if let Err(e) = opened {
                return Some(Err(format!("java.io.FileNotFoundException: {} ({})", path_str, e)));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("path".to_string(), path_id);
                fields.insert("append".to_string(), if append { 1 } else { 0 });
                fields.insert("closed".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/FileOutputStream", "write") => {
            let this_id = ctx.this();
            if field_u32(ctx, this_id, "closed") != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();
            if path.is_empty() {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let mut data: Vec<u8> = Vec::new();
            if ctx.args.len() == 2 {
                if let Some(arg) = ctx.args.get(1) {
                    if let Some(DalvikObject::Array {
                        data: ArrayData::Byte(bytes),
                        ..
                    }) = ctx.vm.heap.get(*arg)
                    {
                        data.extend(bytes.iter().map(|&b| b as u8));
                    } else if let Some(DalvikObject::Array {
                        data: ArrayData::Int(ints),
                        ..
                    }) = ctx.vm.heap.get(*arg)
                    {
                        data.extend(ints.iter().map(|&i| i as u8));
                    } else {
                        data.push(*arg as u8);
                    }
                }
            } else if ctx.args.len() >= 4 {
                let arr_id = ctx.args[1];
                let off = ctx.args[2] as usize;
                let len = ctx.args[3] as usize;

                let total = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data, .. }) => data.len(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };

                let (off, len) = match check_range(off as i32, len as i32, total) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };

                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(bytes),
                    ..
                }) = ctx.vm.heap.get(arr_id)
                {
                    data.extend(bytes[off..off + len].iter().map(|&b| b as u8));
                } else if let Some(DalvikObject::Array {
                    data: ArrayData::Int(ints),
                    ..
                }) = ctx.vm.heap.get(arr_id)
                {
                    data.extend(ints[off..off + len].iter().map(|&i| i as u8));
                }
            }

            if !data.is_empty() {
                use std::io::Write;
                match std::fs::OpenOptions::new().append(true).open(&path).and_then(|mut f| f.write_all(&data)) {
                    Ok(()) => {}
                    Err(e) => return Some(Err(format!("java.io.IOException: {}", e))),
                }
            }

            Some(Ok(None))
        }

        ("java/io/FileOutputStream", "close") => {
            let this_id = ctx.this();
            set_field(ctx, this_id, "closed", 1);
            Some(Ok(None))
        }

        ("java/io/FileOutputStream", "flush") => {
            let this_id = ctx.this();
            if field_u32(ctx, this_id, "closed") != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            Some(Ok(None))
        }

        ("java/io/File", "<init>") => {
            let this_id = ctx.this();
            let path_str = if ctx.args.len() > 2 {
                let p1 = ctx
                    .vm
                    .heap
                    .get_string(ctx.args[1])
                    .map(|s| s.to_string())
                    .or_else(|| get_file_path(ctx.vm, ctx.args[1]))
                    .unwrap_or_default();

                let p2 = ctx.vm.heap.get_string(ctx.args[2]).unwrap_or("");
                if p1.is_empty() {
                    p2.to_string()
                } else {
                    format!("{}/{}", p1, p2)
                }
            } else if ctx.args.len() > 1 {
                ctx.vm
                    .heap
                    .get_string(ctx.args[1])
                    .map(|s| s.to_string())
                    .or_else(|| get_file_path(ctx.vm, ctx.args[1]))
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

        ("java/io/File", "exists") => {
            let this_id = ctx.this();
            let path_opt = get_file_path(ctx.vm, this_id);
            let exists = path_opt.as_ref().map(|p| Path::new(&p).exists()).unwrap_or(false);

            Some(Ok(Some(if exists { 1 } else { 0 })))
        }

        ("java/io/File", "isAbsolute") => {
            let this_id = ctx.this();
            let abs = get_file_path(ctx.vm, this_id)
                .map(|p| Path::new(&p).is_absolute())
                .unwrap_or(false);

            Some(Ok(Some(if abs { 1 } else { 0 })))
        }

        ("java/io/File", "canRead") => {
            let this_id = ctx.this();
            let can = get_file_path(ctx.vm, this_id)
                .map(|p| Path::new(&p).exists())
                .unwrap_or(false);

            Some(Ok(Some(if can { 1 } else { 0 })))
        }
        ("java/io/File", "canWrite") => {
            let this_id = ctx.this();
            let can = get_file_path(ctx.vm, this_id)
                .and_then(|p| std::fs::metadata(&p).ok())
                .map(|m| !m.permissions().readonly())
                .unwrap_or(false);

            Some(Ok(Some(if can { 1 } else { 0 })))
        }
        ("java/io/File", "isFile") => {
            let this_id = ctx.this();
            let is_file = get_file_path(ctx.vm, this_id)
                .map(|p| Path::new(&p).is_file())
                .unwrap_or(false);

            Some(Ok(Some(if is_file { 1 } else { 0 })))
        }

        ("java/io/File", "isDirectory") => {
            let this_id = ctx.this();
            let is_dir = get_file_path(ctx.vm, this_id)
                .map(|p| Path::new(&p).is_dir())
                .unwrap_or(false);

            Some(Ok(Some(if is_dir { 1 } else { 0 })))
        }

        ("java/io/File", "length") => {
            let this_id = ctx.this();
            let len = get_file_path(ctx.vm, this_id)
                .and_then(|p| std::fs::metadata(&p).ok())
                .map(|m| m.len())
                .unwrap_or(0);

            Some(Ok(Some(len)))
        }

        ("java/io/File", "lastModified") => {
            let this_id = ctx.this();
            let time = get_file_path(ctx.vm, this_id)
                .and_then(|p| std::fs::metadata(&p).ok())
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);

            Some(Ok(Some(time)))
        }

        ("java/io/File", "getAbsolutePath")
        | ("java/io/File", "getPath")
        | ("java/io/File", "getAbsoluteFile") => {
            let this_id = ctx.this();
            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let resolved = if ctx.method == "getPath" {
                path
            } else {
                let p = Path::new(&path);

                if p.is_absolute() {
                    path
                } else if let Ok(cwd) = std::env::current_dir() {
                    cwd.join(p).to_string_lossy().to_string()
                } else {
                    path
                }
            };

            let id = ctx.vm.heap.alloc_string(&resolved);
            if ctx.method == "getAbsoluteFile" {
                let mut f = crate::fast_hash::FastHashMap::default();
                f.insert("path".to_string(), id);
                let f_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/io/File;"),
                    fields: f.into(),
                });

                Some(Ok(Some(f_id as u64)))
            } else {
                Some(Ok(Some(id as u64)))
            }
        }

        ("java/io/File", "getCanonicalPath") | ("java/io/File", "getCanonicalFile") => {
            let this_id = ctx.this();
            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let canonical = std::fs::canonicalize(&path)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or(path);

            let clean = canonical.strip_prefix(r"\\?\").unwrap_or(&canonical).to_string();
            let id = ctx.vm.heap.alloc_string(&clean);

            if ctx.method == "getCanonicalFile" {
                let mut f = crate::fast_hash::FastHashMap::default();
                f.insert("path".to_string(), id);
                let f_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/io/File;"),
                    fields: f.into(),
                });

                Some(Ok(Some(f_id as u64)))
            } else {
                Some(Ok(Some(id as u64)))
            }
        }

        ("java/io/File", "getParent") => {
            let this_id = ctx.this();
            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let parent = Path::new(&path).parent().and_then(|p| p.to_str()).unwrap_or("");

            if parent.is_empty() {
                Some(Ok(Some(0)))
            } else {
                let id = ctx.vm.heap.alloc_string(parent);
                Some(Ok(Some(id as u64)))
            }
        }

        ("java/io/File", "getParentFile") => {
            let this_id = ctx.this();
            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let parent = Path::new(&path).parent().and_then(|p| p.to_str()).unwrap_or("");

            if parent.is_empty() {
                Some(Ok(Some(0)))
            } else {
                let id = ctx.vm.heap.alloc_string(parent);
                let mut f = crate::fast_hash::FastHashMap::default();
                f.insert("path".to_string(), id);

                let f_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/io/File;"),
                    fields: f.into(),
                });

                Some(Ok(Some(f_id as u64)))
            }
        }

        ("java/io/File", "mkdir") | ("java/io/File", "mkdirs") => {
            let this_id = ctx.this();
            if let Some(p) = get_file_path(ctx.vm, this_id) {
                let ok = if ctx.method == "mkdirs" {
                    std::fs::create_dir_all(&p).is_ok() && Path::new(&p).is_dir()
                } else {
                    std::fs::create_dir(&p).is_ok()
                };
                Some(Ok(Some(if ok { 1 } else { 0 })))
            } else {
                Some(Ok(Some(0)))
            }
        }

        ("java/io/File", "getName") => {
            let this_id = ctx.this();
            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let name = Path::new(&path).file_name().and_then(|n| n.to_str()).unwrap_or("");
            let id = ctx.vm.heap.alloc_string(name);

            Some(Ok(Some(id as u64)))
        }

        ("java/io/File", "list") => {
            let this_id = ctx.this();
            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();

            if let Ok(entries) = std::fs::read_dir(&path) {
                let mut name_ids = Vec::new();
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    name_ids.push(ctx.vm.heap.alloc_string(&name));
                }

                let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("Ljava/lang/String;"),
                    data: ArrayData::Object(name_ids),
                });

                return Some(Ok(Some(arr_id as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/io/File", "listFiles") => {
            let this_id = ctx.this();
            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();

            if let Ok(entries) = std::fs::read_dir(&path) {
                let mut file_ids = Vec::new();
                for entry in entries.flatten() {
                    let p = entry.path().to_string_lossy().to_string();
                    let pid = ctx.vm.heap.alloc_string(&p);
                    let mut f = crate::fast_hash::FastHashMap::default();

                    f.insert("path".to_string(), pid);
                    let fid = ctx.vm.heap.alloc(DalvikObject::Instance {
                        class_name: crate::vm::intern_class_name("Ljava/io/File;"),
                        fields: f.into(),
                    });

                    file_ids.push(fid);
                }

                let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("Ljava/io/File;"),
                    data: ArrayData::Object(file_ids),
                });

                return Some(Ok(Some(arr_id as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/io/File", "createNewFile") => {
            let this_id = ctx.this();
            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let ok = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).is_ok();

            Some(Ok(Some(if ok { 1 } else { 0 })))
        }

        ("java/io/File", "delete") => {
            let this_id = ctx.this();
            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let ok = std::fs::remove_file(&path)
                .or_else(|_| std::fs::remove_dir(&path))
                .is_ok();

            Some(Ok(Some(if ok { 1 } else { 0 })))
        }

        ("java/io/File", "toPath") => {
            let this_id = ctx.this();
            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let path_id = ctx.vm.heap.alloc_string(&path);
            let mut f = crate::fast_hash::FastHashMap::default();

            f.insert("path".to_string(), path_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/file/Path;"),
                fields: f.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/io/File", "toURI") => {
            let this_id = ctx.this();
            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let uri_str = format!("file:///{}", path.replace('\\', "/").trim_start_matches('/'));
            let uri_str_id = ctx.vm.heap.alloc_string(&uri_str);
            let mut f = crate::fast_hash::FastHashMap::default();

            f.insert("string".to_string(), uri_str_id);
            let uri_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/net/URI;"),
                fields: f.into(),
            });

            Some(Ok(Some(uri_id as u64)))
        }

        ("java/io/File", "createTempFile") => {
            let prefix_id = ctx.arg(0);
            let suffix_id = ctx.arg(1);
            let dir_id = if ctx.args.len() > 2 { ctx.arg(2) } else { 0 };

            let prefix = ctx.vm.heap.get_string(prefix_id).unwrap_or("tmp");
            let suffix_str = if suffix_id != 0 {
                ctx.vm.heap.get_string(suffix_id).unwrap_or(".tmp")
            } else {
                ".tmp"
            };

            let suffix = if suffix_str.is_empty() { ".tmp" } else { suffix_str };
            let dir = if dir_id != 0 {
                get_file_path(ctx.vm, dir_id).unwrap_or_else(|| std::env::temp_dir().to_string_lossy().to_string())
            } else {
                std::env::temp_dir().to_string_lossy().to_string()
            };

            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);

            if prefix.len() < 3 || prefix.contains('/') || prefix.contains('\\') || suffix.contains('/') || suffix.contains('\\') {
                return Some(Err("java.lang.IllegalArgumentException: Invalid prefix or suffix".to_string()));
            }

            let mut full_path = std::path::PathBuf::new();
            let mut created = false;
            for attempt in 0..100u32 {
                let filename = format!("{}{:x}-{}-{}{}", prefix, now, std::process::id(), attempt, suffix);
                full_path = std::path::Path::new(&dir).join(filename);

                if std::fs::OpenOptions::new().write(true).create_new(true).open(&full_path).is_ok() {
                    created = true;
                    break;
                }
            }

            if !created {
                return Some(Err("java.io.IOException: Unable to create temporary file".to_string()));
            }

            let path_str = full_path.to_string_lossy().to_string();
            let path_str_id = ctx.vm.heap.alloc_string(&path_str);
            let mut fields = crate::fast_hash::FastHashMap::default();

            fields.insert("path".to_string(), path_str_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/File;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }
        _ => None,
    }
}
