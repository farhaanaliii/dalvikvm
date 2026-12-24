use std::path::Path;

use crate::vm::{ArrayData, DalvikObject};
use super::super::common::{field_u32 as vm_field_u32, file_not_found, get_file_path, set_field as vm_set_field, to_i8_vec};
use super::super::call::NativeCall;

const MAX_SLURP_BYTES: u64 = 512 * 1024 * 1024;

fn field_u32(ctx: &NativeCall, id: u32, name: &str) -> u32 {
    vm_field_u32(ctx.vm, id, name)
}

fn set_field(ctx: &mut NativeCall, id: u32, name: &str, value: u32) {
    vm_set_field(ctx.vm, id, name, value)
}

fn check_range(off: i32, len: i32, total: usize) -> Result<(usize, usize), String> {
    if off < 0 || len < 0 || off as i64 + len as i64 > total as i64 {
        return Err("java.lang.IndexOutOfBoundsException".to_string());
    }

    Ok((off as usize, len as usize))
}

fn drive_prefix(path: &str) -> Option<&str> {
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some(&path[..2])
    } else {
        None
    }
}

fn slash_separators(path: &str) -> String {
    if cfg!(windows) || drive_prefix(path).is_some() || path.starts_with("\\\\") {
        path.replace('\\', "/")
    } else {
        path.to_string()
    }
}

fn normalize_lexical(path: &str) -> String {
    let unified = slash_separators(path);
    let mut rest = unified.as_str();
    let mut prefix = String::new();
    let mut rooted = false;

    if let Some(drive) = drive_prefix(rest) {
        prefix = drive.to_string();
        rest = &rest[2..];
        rooted = rest.starts_with('/');
    } else if let Some(unc) = rest.strip_prefix("//") {
        let mut split = unc.splitn(3, '/');
        let server = split.next().unwrap_or("");
        let share = split.next().unwrap_or("");
        prefix = format!("//{}/{}", server, share);
        rest = split.next().unwrap_or("");
        rooted = true;
    } else if rest.starts_with('/') {
        rooted = true;
        let trimmed = rest.trim_start_matches('/');
        if let Some(drive) = drive_prefix(trimmed) {
            prefix = drive.to_string();
            rest = &trimmed[2..];
        }
    }

    let mut parts: Vec<&str> = Vec::new();

    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().map(|s| *s != "..").unwrap_or(false) {
                    parts.pop();
                } else if !rooted {
                    parts.push("..");
                }
            }
            _ => parts.push(part),
        }
    }

    let joined = parts.join("/");
    if rooted {
        if prefix.is_empty() {
            format!("/{}", joined)
        } else if joined.is_empty() {
            format!("{}/", prefix)
        } else {
            format!("{}/{}", prefix, joined)
        }
    } else if prefix.is_empty() {
        joined
    } else {
        format!("{}{}", prefix, joined)
    }
}

fn absolutize_path(path: &str, cwd: &Path) -> String {
    let cwd = slash_separators(&cwd.to_string_lossy());

    if path.is_empty() {
        return cwd;
    }

    let path = slash_separators(path);
    let drive = drive_prefix(&path);
    let rooted = path.starts_with('/');

    if drive.is_some() && path[2..].starts_with('/') {
        return path;
    }

    if path.starts_with("//") {
        return path;
    }

    if rooted {
        let trimmed = path.trim_start_matches('/');
        if drive_prefix(trimmed).is_some() {
            return trimmed.to_string();
        }

        if let Some(cwd_drive) = drive_prefix(&cwd) {
            return format!("{}{}", cwd_drive, path);
        }

        return path;
    }

    if drive.is_some() {
        return path;
    }

    let base = cwd.trim_end_matches('/');
    if base.is_empty() {
        format!("/{}", path)
    } else {
        format!("{}/{}", base, path)
    }
}

fn canonical_path(path: &str) -> String {
    let cwd = std::env::current_dir().unwrap_or_else(|_| Path::new("/").to_path_buf());
    let absolute = absolutize_path(path, &cwd);
    let mut ancestor = Path::new(&absolute).to_path_buf();
    let mut remainder: Vec<String> = Vec::new();

    loop {
        if let Ok(real) = std::fs::canonicalize(&ancestor) {
            let mut full = real.to_string_lossy().to_string();
            let clean = full.strip_prefix(r"\\?\").map(|s| s.to_string()).unwrap_or_else(|| full.clone());
            full = clean;
            for part in remainder.iter().rev() {
                if !full.ends_with('/') {
                    full.push('/');
                }

                full.push_str(part);
            }

            return normalize_lexical(&full);
        }

        match ancestor.file_name() {
            Some(name) => {
                remainder.push(name.to_string_lossy().to_string());
                ancestor.pop();
            }
            None => return normalize_lexical(&absolute),
        }
    }
}

fn join_parent_child(parent: &str, child: &str) -> String {
    if parent.is_empty() {
        return child.to_string();
    }

    if child.is_empty() {
        return parent.to_string();
    }

    let child = child.trim_start_matches('/');

    if parent.ends_with('/') {
        format!("{}{}", parent, child)
    } else {
        format!("{}/{}", parent, child)
    }
}

fn file_uri_string(absolute: &str, is_dir: bool) -> String {
    let path = absolute.replace('\\', "/");
    let mut out = String::from("file://");
    if !path.starts_with('/') {
        out.push('/');
    }

    for byte in path.bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':' | b'@' | b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'=');
        if keep {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }

    if is_dir && !out.ends_with('/') {
        out.push('/');
    }

    out
}

#[cfg_attr(not(unix), allow(dead_code))]
fn permission_allows(mode: u32, file_uid: u32, file_gid: u32, uid: u32, gid: u32, write: bool) -> bool {
    let shift = if uid == file_uid {
        6
    } else if gid == file_gid {
        3
    } else {
        0
    };

    let bit = if write { 0o2 } else { 0o4 };
    mode & (bit << shift) != 0
}

#[cfg_attr(not(unix), allow(dead_code))]
fn effective_ids() -> (Option<u32>, Option<u32>) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mut uid = None;
    let mut gid = None;

    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            uid = rest.split_whitespace().nth(1).and_then(|v| v.parse().ok());
        }

        if let Some(rest) = line.strip_prefix("Gid:") {
            gid = rest.split_whitespace().nth(1).and_then(|v| v.parse().ok());
        }
    }

    (uid, gid)
}

fn can_access(path: &str, write: bool) -> bool {
    let metadata = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(_) => return false,
    };

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (uid, gid) = effective_ids();
        match (uid, gid) {
            (Some(uid), Some(gid)) => permission_allows(metadata.mode(), metadata.uid(), metadata.gid(), uid, gid, write),
            _ => metadata.mode() & if write { 0o222 } else { 0o444 } != 0,
        }
    }

    #[cfg(not(unix))]
    {
        if write {
            !metadata.permissions().readonly()
        } else {
            true
        }
    }
}

pub fn invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/io/RandomAccessFile", "<init>") => {
            let this_id = ctx.this();
            if ctx.arg(1) == 0 || ctx.arg(2) == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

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

            let mode = if ctx.args.len() > 2 {
                ctx.vm.heap.get_string(ctx.arg(2)).unwrap_or("r").to_string()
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
                Err(e) => return Some(Err(file_not_found(&path_str, &e))),
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_PATH.to_string(), path_id);
                fields.insert("mode".to_string(), mode_id);
                fields.insert(crate::vm::FIELD_POS.to_string(), 0);
                fields.insert(crate::vm::FIELD_POS_HI.to_string(), 0);
                fields.insert(crate::vm::FIELD_CLOSED.to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/RandomAccessFile", "getChannel") => {
            let this_id = ctx.this();
            let writable = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields
                    .get("mode")
                    .and_then(|&mode_id| ctx.vm.heap.get_string(mode_id))
                    .is_some_and(|mode| mode.contains('w')),
                _ => false,
            };
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("raf".to_string(), this_id);
            fields.insert("readable".to_string(), 1);
            fields.insert("writable".to_string(), if writable { 1 } else { 0 });
            fields.insert("append".to_string(), 0);

            let chan_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/channels/FileChannel;"),
                fields: fields.into(),
            });

            Some(Ok(Some(chan_id as u64)))
        }

        ("java/io/RandomAccessFile", "length") => {
            let this_id = ctx.this();
            if field_u32(ctx, this_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            if let Some(file) = ctx.vm.open_files.get(&this_id) {
                return match file.metadata() {
                    Ok(m) => Some(Ok(Some(m.len()))),
                    Err(e) => Some(Err(format!("java.io.IOException: {}", e))),
                };
            }

            let len = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields
                    .get(crate::vm::FIELD_PATH)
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
            if field_u32(ctx, this_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let pos = ctx.arg_u64(1);
            if (pos as i64) < 0 {
                return Some(Err("java.io.IOException: Negative seek offset".to_string()));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_POS.to_string(), (pos & 0xffffffff) as u32);
                fields.insert(crate::vm::FIELD_POS_HI.to_string(), (pos >> 32) as u32);
            }

            Some(Ok(None))
        }

        ("java/io/RandomAccessFile", "getFilePointer") => {
            let this_id = ctx.this();
            if field_u32(ctx, this_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let pos = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_POS_HI).copied().unwrap_or(0) as u64;

                    low | (high << 32)
                }
                _ => 0,
            };

            Some(Ok(Some(pos)))
        }

        ("java/io/RandomAccessFile", crate::vm::METHOD_CLOSE) => {
            let this_id = ctx.this();
            ctx.vm.open_files.remove(&this_id);
            set_field(ctx, this_id, crate::vm::FIELD_CLOSED, 1);
            Some(Ok(None))
        }

        ("java/io/RandomAccessFile", "setLength") => {
            let this_id = ctx.this();
            let new_len = ctx.arg_u64(1);
            let path_opt = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get(crate::vm::FIELD_PATH).and_then(|&pid| ctx.vm.heap.get_string(pid)).map(|s| s.to_string())
            } else {
                None
            };

            let _ = path_opt;
            if field_u32(ctx, this_id, crate::vm::FIELD_CLOSED) != 0 {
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
            if field_u32(ctx, this_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let mode_id = field_u32(ctx, this_id, "mode");
            let writable = ctx.vm.heap.get_string(mode_id).map(|m| m.contains('w')).unwrap_or(false);
            if !writable {
                return Some(Err("java.io.IOException: Bad file descriptor".to_string()));
            }

            let pos = field_u32(ctx, this_id, crate::vm::FIELD_POS) as u64 | ((field_u32(ctx, this_id, crate::vm::FIELD_POS_HI) as u64) << 32);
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

                set_field(ctx, this_id, crate::vm::FIELD_POS, ((pos + 1) & 0xffffffff) as u32);
                set_field(ctx, this_id, crate::vm::FIELD_POS_HI, ((pos + 1) >> 32) as u32);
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
            set_field(ctx, this_id, crate::vm::FIELD_POS, (new_pos & 0xffffffff) as u32);
            set_field(ctx, this_id, crate::vm::FIELD_POS_HI, (new_pos >> 32) as u32);
            Some(Ok(None))
        }

        ("java/io/RandomAccessFile", "read") => {
            let this_id = ctx.this();
            if field_u32(ctx, this_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let pos = field_u32(ctx, this_id, crate::vm::FIELD_POS) as u64 | ((field_u32(ctx, this_id, crate::vm::FIELD_POS_HI) as u64) << 32);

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

                set_field(ctx, this_id, crate::vm::FIELD_POS, ((pos + 1) & 0xffffffff) as u32);
                set_field(ctx, this_id, crate::vm::FIELD_POS_HI, ((pos + 1) >> 32) as u32);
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
            set_field(ctx, this_id, crate::vm::FIELD_POS, (new_pos & 0xffffffff) as u32);
            set_field(ctx, this_id, crate::vm::FIELD_POS_HI, (new_pos >> 32) as u32);
            Some(Ok(Some(n as u64)))
        }

        ("java/io/FileInputStream", "<init>") => {
            let this_id = ctx.this();
            if ctx.arg(1) == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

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
                    fields.insert(crate::vm::FIELD_BUF.to_string(), arr_id);
                    fields.insert(crate::vm::FIELD_POS.to_string(), 0);
                    fields.insert(crate::vm::FIELD_COUNT.to_string(), len as u32);
                    fields.insert(crate::vm::FIELD_CLOSED.to_string(), 0);
                }
            } else if let Err(e) = slurp {
                return Some(Err(file_not_found(&path_str, &e)));
            }

            Some(Ok(None))
        }

        ("java/io/FileOutputStream", "<init>") => {
            let this_id = ctx.this();
            if ctx.arg(1) == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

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

            let append = ctx.arg(2) != 0;
            let path_id = ctx.vm.heap.alloc_string(&path_str);

            let opened = std::fs::OpenOptions::new().write(true).create(true).append(append).truncate(!append).open(&path_str);
            if let Err(e) = opened {
                return Some(Err(file_not_found(&path_str, &e)));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_PATH.to_string(), path_id);
                fields.insert("append".to_string(), if append { 1 } else { 0 });
                fields.insert(crate::vm::FIELD_CLOSED.to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/FileOutputStream", "write") => {
            let this_id = ctx.this();
            if field_u32(ctx, this_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();
            if path.is_empty() {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let data = match super::parse_byte_arg(ctx) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };

            use std::io::Write;
            match std::fs::OpenOptions::new().create(true).append(true).open(&path).and_then(|mut f| f.write_all(&data)) {
                Ok(()) => Some(Ok(None)),
                Err(e) => Some(Err(format!("java.io.IOException: {} ({})", path, e))),
            }
        }

        ("java/io/FileOutputStream", crate::vm::METHOD_CLOSE) => {
            let this_id = ctx.this();
            set_field(ctx, this_id, crate::vm::FIELD_CLOSED, 1);
            Some(Ok(None))
        }

        ("java/io/FileOutputStream", "flush") => {
            let this_id = ctx.this();
            if field_u32(ctx, this_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            Some(Ok(None))
        }

        ("java/io/File", "<init>") => {
            let this_id = ctx.this();
            let path_str = if ctx.args.len() > 2 {
                let child = match ctx.vm.heap.get_string(ctx.arg(2)) {
                    Some(s) => s.to_string(),
                    None => return Some(Err("java.lang.NullPointerException".to_string())),
                };

                let parent = if ctx.arg(1) == 0 {
                    String::new()
                } else {
                    ctx.vm.heap.get_string(ctx.arg(1)).map(|s| s.to_string()).or_else(|| get_file_path(ctx.vm, ctx.arg(1))).unwrap_or_default()
                };

                join_parent_child(&parent, &child)
            } else if ctx.args.len() > 1 {
                if ctx.arg(1) == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                ctx.vm.heap.get_string(ctx.arg(1)).map(|s| s.to_string()).or_else(|| get_file_path(ctx.vm, ctx.arg(1))).unwrap_or_default()
            } else {
                String::new()
            };

            let path_id = ctx.vm.heap.alloc_string(&path_str);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_PATH.to_string(), path_id);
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
            let can = get_file_path(ctx.vm, this_id).map(|p| can_access(&p, false)).unwrap_or(false);
            Some(Ok(Some(if can { 1 } else { 0 })))
        }
        ("java/io/File", "canWrite") => {
            let this_id = ctx.this();
            let can = get_file_path(ctx.vm, this_id).map(|p| can_access(&p, true)).unwrap_or(false);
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
            } else if let Ok(cwd) = std::env::current_dir() {
                absolutize_path(&path, &cwd)
            } else {
                path
            };

            let id = ctx.vm.heap.alloc_string(&resolved);
            if ctx.method == "getAbsoluteFile" {
                let mut f = crate::hash::InternalMap::default();
                f.insert(crate::vm::FIELD_PATH.to_string(), id);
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
            let clean = canonical_path(&path);
            let id = ctx.vm.heap.alloc_string(&clean);

            if ctx.method == "getCanonicalFile" {
                let mut f = crate::hash::InternalMap::default();
                f.insert(crate::vm::FIELD_PATH.to_string(), id);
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
                let mut f = crate::hash::InternalMap::default();
                f.insert(crate::vm::FIELD_PATH.to_string(), id);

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
                    if Path::new(&p).exists() {
                        false
                    } else {
                        std::fs::create_dir_all(&p).is_ok() && Path::new(&p).is_dir()
                    }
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
                    let p = join_parent_child(&path, &entry.file_name().to_string_lossy());
                    let pid = ctx.vm.heap.alloc_string(&p);
                    let mut f = crate::hash::InternalMap::default();

                    f.insert(crate::vm::FIELD_PATH.to_string(), pid);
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
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => Some(Ok(Some(1))),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Some(Ok(Some(0))),
                Err(e) => Some(Err(format!("java.io.IOException: {} ({})", path, e))),
            }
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
            let mut f = crate::hash::InternalMap::default();

            f.insert(crate::vm::FIELD_PATH.to_string(), path_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/file/Path;"),
                fields: f.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/io/File", "toURI") => {
            let this_id = ctx.this();
            let path = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let cwd = std::env::current_dir().unwrap_or_else(|_| Path::new("/").to_path_buf());
            let absolute = absolutize_path(&path, &cwd);
            let uri_str = file_uri_string(&absolute, Path::new(&absolute).is_dir());
            let uri_str_id = ctx.vm.heap.alloc_string(&uri_str);
            let mut f = crate::hash::InternalMap::default();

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

            let prefix = match ctx.vm.heap.get_string(prefix_id) {
                Some(s) => s.to_string(),
                None => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let suffix = if suffix_id != 0 {
                ctx.vm.heap.get_string(suffix_id).unwrap_or(".tmp").to_string()
            } else {
                ".tmp".to_string()
            };

            let dir = if dir_id != 0 {
                match get_file_path(ctx.vm, dir_id) {
                    Some(d) => d,
                    None => return Some(Err("java.io.IOException: Invalid directory".to_string())),
                }
            } else {
                std::env::temp_dir().to_string_lossy().to_string()
            };

            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);

            if prefix.chars().count() < 3 || prefix.contains('/') || prefix.contains('\\') || suffix.contains('/') || suffix.contains('\\') {
                return Some(Err("java.lang.IllegalArgumentException: Invalid prefix or suffix".to_string()));
            }

            let mut created_name = String::new();
            let mut created = false;
            for attempt in 0..100u32 {
                let filename = format!("{}{:x}-{}-{}{}", prefix, now, std::process::id(), attempt, suffix);
                let full_path = std::path::Path::new(&dir).join(&filename);
                created_name = filename;

                if std::fs::OpenOptions::new().write(true).create_new(true).open(&full_path).is_ok() {
                    created = true;
                    break;
                }
            }

            if !created {
                return Some(Err("java.io.IOException: Unable to create temporary file".to_string()));
            }

            let path_str = join_parent_child(&slash_separators(&dir), &created_name);
            let path_str_id = ctx.vm.heap.alloc_string(&path_str);
            let mut fields = crate::hash::InternalMap::default();

            fields.insert(crate::vm::FIELD_PATH.to_string(), path_str_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/File;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_paths() {
        assert_eq!(normalize_lexical("/a/b/../c/./d"), "/a/c/d");
        assert_eq!(normalize_lexical("/a/../../b"), "/b");
        assert_eq!(normalize_lexical("a/../b"), "b");
        assert_eq!(normalize_lexical("../a"), "../a");
        assert_eq!(normalize_lexical("/"), "/");
        assert_eq!(normalize_lexical("G:/a/b/../c"), "G:/a/c");
        assert_eq!(normalize_lexical("G:\\a\\..\\b"), "G:/b");
        assert_eq!(normalize_lexical("/G:/a/b"), "G:/a/b");
        assert_eq!(normalize_lexical("//server/share/a/../b"), "//server/share/b");
    }

    #[test]
    fn absolutize_paths() {
        assert_eq!(absolutize_path("x/y", Path::new("/work")), "/work/x/y");
        assert_eq!(absolutize_path("/x/y", Path::new("/work")), "/x/y");
        assert_eq!(absolutize_path("", Path::new("/work")), "/work");
        assert_eq!(absolutize_path("x/y", Path::new("G:/work")), "G:/work/x/y");
        assert_eq!(absolutize_path("/x/y", Path::new("G:/work")), "G:/x/y");
        assert_eq!(absolutize_path("G:/x/y", Path::new("/work")), "G:/x/y");
        assert_eq!(absolutize_path("x", Path::new("/")), "/x");
    }

    #[test]
    fn join_parent_child_paths() {
        assert_eq!(join_parent_child("/a", "b"), "/a/b");
        assert_eq!(join_parent_child("/a/", "b"), "/a/b");
        assert_eq!(join_parent_child("/a", "/b"), "/a/b");
        assert_eq!(join_parent_child("", "b"), "b");
        assert_eq!(join_parent_child("/a", ""), "/a");
    }

    #[test]
    fn file_uri_encoding() {
        assert_eq!(file_uri_string("/tmp/a b#c", false), "file:///tmp/a%20b%23c");
        assert_eq!(file_uri_string("/tmp/dir", true), "file:///tmp/dir/");
        assert_eq!(file_uri_string("/tmp/dir/", true), "file:///tmp/dir/");
    }

    #[test]
    fn permission_bits() {
        assert!(permission_allows(0o400, 10, 20, 10, 99, false));
        assert!(!permission_allows(0o400, 10, 20, 10, 99, true));
        assert!(permission_allows(0o020, 10, 20, 99, 20, true));
        assert!(!permission_allows(0o020, 10, 20, 99, 88, true));
        assert!(permission_allows(0o004, 10, 20, 99, 88, false));
        assert!(!permission_allows(0o000, 10, 20, 10, 20, false));
    }
}
