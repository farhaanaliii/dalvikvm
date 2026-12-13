use std::path::Path;

use crate::vm::{ArrayData, DalvikObject};
use super::super::common::{get_file_path, to_i8_vec};
use super::super::context::NativeContext;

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

            if mode.contains('w') {
                if let Some(p) = Path::new(&path_str).parent() {
                    let _ = std::fs::create_dir_all(p);
                }

                if !Path::new(&path_str).exists() {
                    let _ = std::fs::OpenOptions::new()
                        .write(true)
                        .create(true)
                        .truncate(false)
                        .open(&path_str);
                }
            }

            let path_id = ctx.vm.heap.alloc_string(&path_str);
            let mode_id = ctx.vm.heap.alloc_string(&mode);
            let is_write = mode.contains('w');

            if let Ok(file) = std::fs::OpenOptions::new()
                .read(true)
                .write(is_write)
                .create(is_write)
                .open(&path_str)
            {
                ctx.vm.open_files.insert(this_id, file);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("path".to_string(), path_id);
                fields.insert("mode".to_string(), mode_id);
                fields.insert("pos".to_string(), 0);
                fields.insert("pos_hi".to_string(), 0);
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
            let pos = ctx.arg_u64(1);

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

            if let Some(file) = ctx.vm.open_files.get_mut(&this_id) {
                let _ = file.set_len(new_len);
            } else if let Some(path) = path_opt {
                let _ = std::fs::File::options()
                    .write(true)
                    .open(path)
                    .and_then(|f| f.set_len(new_len));
            }

            Some(Ok(None))
        }

        ("java/io/RandomAccessFile", "write") => {
            let this_id = ctx.this();
            let (path_opt, pos) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let p = fields.get("path").and_then(|&pid| ctx.vm.heap.get_string(pid)).map(|s| s.to_string());
                    let low = fields.get("pos").copied().unwrap_or(0) as u64;
                    let high = fields.get("pos_hi").copied().unwrap_or(0) as u64;

                    (p, low | (high << 32))
                }
                _ => (None, 0),
            };

            let bytes_id = ctx.arg(1);
            let off = if ctx.args.len() > 2 { ctx.arg(2) as usize } else { 0 };
            let len = if ctx.args.len() > 3 {
                ctx.arg(3) as usize
            } else if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(bytes_id) {
                b.len()
            } else {
                0
            };

            if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(bytes_id) {
                if off + len <= b.len() {
                    let slice: Vec<u8> = b[off..off + len].iter().map(|&x| x as u8).collect();
                    use std::io::{Seek, Write};

                    if let Some(file) = ctx.vm.open_files.get_mut(&this_id) {
                        let _ = file.seek(std::io::SeekFrom::Start(pos));
                        let _ = file.write_all(&slice);
                    } else if let Some(ref path) = path_opt {
                        if let Ok(mut file) = std::fs::OpenOptions::new().write(true).open(path) {
                            let _ = file.seek(std::io::SeekFrom::Start(pos));
                            let _ = file.write_all(&slice);

                            ctx.vm.open_files.insert(this_id, file);
                        }
                    }

                    let new_pos = pos + len as u64;
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert("pos".to_string(), (new_pos & 0xffffffff) as u32);
                        fields.insert("pos_hi".to_string(), (new_pos >> 32) as u32);
                    }
                }
            }

            Some(Ok(None))
        }

        ("java/io/RandomAccessFile", "read") => {
            let this_id = ctx.this();
            let (path_opt, pos) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let p = fields.get("path").and_then(|&pid| ctx.vm.heap.get_string(pid)).map(|s| s.to_string());
                    let low = fields.get("pos").copied().unwrap_or(0) as u64;
                    let high = fields.get("pos_hi").copied().unwrap_or(0) as u64;

                    (p, low | (high << 32))
                }
                _ => (None, 0),
            };

            use std::io::{Seek, Read};
            if ctx.shorty == "I" {
                let mut buf = [0u8; 1];
                let read_ok = if let Some(file) = ctx.vm.open_files.get_mut(&this_id) {
                    if file.seek(std::io::SeekFrom::Start(pos)).is_ok() {
                        file.read(&mut buf).ok()
                    } else {
                        None
                    }
                } else if let Some(ref path) = path_opt {
                    if let Ok(mut file) = std::fs::File::open(path) {
                        if file.seek(std::io::SeekFrom::Start(pos)).is_ok() {
                            let r = file.read(&mut buf).ok();

                            ctx.vm.open_files.insert(this_id, file);
                            r
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };

                if let Some(n) = read_ok {
                    if n > 0 {
                        let new_pos = pos + 1;
                        if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                            fields.insert("pos".to_string(), (new_pos & 0xffffffff) as u32);
                            fields.insert("pos_hi".to_string(), (new_pos >> 32) as u32);
                        }

                        return Some(Ok(Some(buf[0] as u64)));
                    }
                }

                return Some(Ok(Some(0xffffffff)));
            }

            let bytes_id = ctx.arg(1);
            let off = if ctx.args.len() > 2 { ctx.arg(2) as usize } else { 0 };
            let len = if ctx.args.len() > 3 {
                ctx.arg(3) as usize
            } else if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(bytes_id) {
                b.len()
            } else {
                0
            };

            let mut buf = vec![0u8; len];
            let read_ok = if let Some(file) = ctx.vm.open_files.get_mut(&this_id) {
                if file.seek(std::io::SeekFrom::Start(pos)).is_ok() {
                    file.read(&mut buf).ok()
                } else {
                    None
                }
            } else if let Some(ref path) = path_opt {
                if let Ok(mut file) = std::fs::File::open(path) {
                    if file.seek(std::io::SeekFrom::Start(pos)).is_ok() {
                        let r = file.read(&mut buf).ok();

                        ctx.vm.open_files.insert(this_id, file);
                        r
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };

            if let Some(n) = read_ok {
                if n == 0 {
                    return Some(Ok(Some(0xffffffff)));
                }

                if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(bytes_id) {
                    for i in 0..n {
                        if off + i < b.len() {
                            b[off + i] = buf[i] as i8;
                        }
                    }
                }

                let new_pos = pos + n as u64;
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("pos".to_string(), (new_pos & 0xffffffff) as u32);
                    fields.insert("pos_hi".to_string(), (new_pos >> 32) as u32);
                }

                return Some(Ok(Some(n as u64)));
            }

            Some(Ok(Some(0xffffffff)))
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

            if let Ok(bytes) = std::fs::read(&path_str) {
                let len = bytes.len();
                let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("B"),
                    data: ArrayData::Byte(to_i8_vec(&bytes)),
                });

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("buf".to_string(), arr_id);
                    fields.insert("pos".to_string(), 0);
                    fields.insert("count".to_string(), len as u32);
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

            if let Some(p) = Path::new(&path_str).parent() {
                let _ = std::fs::create_dir_all(p);
            }

            if !append {
                let _ = std::fs::File::create(&path_str);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("path".to_string(), path_id);
                fields.insert("append".to_string(), if append { 1 } else { 0 });
            }

            Some(Ok(None))
        }

        ("java/io/FileOutputStream", "write") => {
            let this_id = ctx.this();
            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();

            if path.is_empty() {
                return Some(Ok(None));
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

                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(bytes),
                    ..
                }) = ctx.vm.heap.get(arr_id)
                {
                    let end = (off + len).min(bytes.len());
                    if off < bytes.len() {
                        data.extend(bytes[off..end].iter().map(|&b| b as u8));
                    }
                } else if let Some(DalvikObject::Array {
                    data: ArrayData::Int(ints),
                    ..
                }) = ctx.vm.heap.get(arr_id)
                {
                    let end = (off + len).min(ints.len());
                    if off < ints.len() {
                        data.extend(ints[off..end].iter().map(|&i| i as u8));
                    }
                }
            }

            if !data.is_empty() {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(&path)
                {
                    let _ = f.write_all(&data);
                }
            }

            Some(Ok(None))
        }

        ("java/io/FileOutputStream", "close") | ("java/io/FileOutputStream", "flush") => {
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
        ("java/io/File", "canWrite") => Some(Ok(Some(1))),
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
                let ok = std::fs::create_dir_all(&p).is_ok();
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
            let ok = std::fs::File::create(&path).is_ok();

            Some(Ok(Some(if ok { 1 } else { 0 })))
        }

        ("java/io/File", "delete") => {
            let this_id = ctx.this();
            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let ok = std::fs::remove_file(&path)
                .or_else(|_| std::fs::remove_dir_all(&path))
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

            let filename = format!("{}{:x}{}", prefix, now, suffix);
            let full_path = std::path::Path::new(&dir).join(filename);
            let _ = std::fs::File::create(&full_path);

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
