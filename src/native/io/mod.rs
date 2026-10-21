pub mod file;

use crate::vm::{ArrayData, DalvikObject};
use super::common::{format_arg, get_file_path};
use super::context::NativeContext;

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    if let Some(res) = file::invoke(ctx) {
        return Some(res);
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
                let obj_id = ctx.args[1];
                if obj_id == 0 {
                    "null".to_string()
                } else if let Some(DalvikObject::String(s)) = ctx.vm.heap.get(obj_id) {
                    s.clone()
                } else if let Some(s) = ctx.vm.heap.get_string(obj_id) {
                    s.to_string()
                } else if let Ok(s_id) = crate::interp::invoke_instance_method(ctx.vm, obj_id, "toString", &[]) {
                    ctx.vm.heap.get_string(s_id as u32).unwrap_or("").to_string()
                } else {
                    format_arg(ctx.vm, ctx.shorty, &ctx.args[1..])
                }
            } else {
                format_arg(ctx.vm, ctx.shorty, &ctx.args[1..])
            };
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
                let obj_id = ctx.args[1];
                if obj_id == 0 {
                    "null".to_string()
                } else if let Some(DalvikObject::String(s)) = ctx.vm.heap.get(obj_id) {
                    s.clone()
                } else if let Some(s) = ctx.vm.heap.get_string(obj_id) {
                    s.to_string()
                } else if let Ok(s_id) = crate::interp::invoke_instance_method(ctx.vm, obj_id, "toString", &[]) {
                    ctx.vm.heap.get_string(s_id as u32).unwrap_or("").to_string()
                } else {
                    format_arg(ctx.vm, ctx.shorty, &ctx.args[1..])
                }
            } else {
                format_arg(ctx.vm, ctx.shorty, &ctx.args[1..])
            };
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
                let buf_id = ctx.args[1];
                let count = if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get(buf_id) {
                    data.len() as u32
                } else {
                    0
                };
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("buf".to_string(), buf_id);
                    fields.insert("pos".to_string(), 0);
                    fields.insert("count".to_string(), count);
                }
            }
            Some(Ok(None))
        }
        (c, "read") if c.ends_with("InputStream") => {
            let this_id = ctx.this();
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
                if let Some(&handle) = fields.get("socket_handle") {
                    let args = ctx.args.to_vec();
                    return Some(crate::native::net::read_socket_stream(ctx.vm, handle, &args));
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
                    let (off, len) = if ctx.args.len() >= 4 {
                        (ctx.args[2] as usize, ctx.args[3] as usize)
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
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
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
                let low = ctx.args[1] as u64;
                let high = ctx.args[2] as u64;
                (low | (high << 32)) as usize
            } else {
                ctx.arg(1) as usize
            };
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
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
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&handle) = fields.get("socket_handle") {
                    crate::native::net::close_socket_handle(handle);
                }
            }
            Some(Ok(None))
        }
        (c, "<init>")
            if c.ends_with("BufferedInputStream") || c.ends_with("FilterInputStream") =>
        {
            let this_id = ctx.this();
            if ctx.args.len() > 1 {
                let in_id = ctx.args[1];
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
                let out_id = ctx.args[1];
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("out".to_string(), out_id);
                }
            }
            Some(Ok(None))
        }
        (c, "write") if c.ends_with("OutputStream") => {
            let this_id = ctx.this();
            let is_baos = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => {
                    class_name == "Ljava/io/ByteArrayOutputStream;"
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
                        let src_id = ctx.args[1];
                        let off = ctx.args[2] as usize;
                        let len = ctx.args[3] as usize;
                        let src_bytes = if let Some(DalvikObject::Array {
                            data: ArrayData::Byte(b),
                            ..
                        }) = ctx.vm.heap.get(src_id)
                        {
                            let end = (off + len).min(b.len());
                            b[off..end].to_vec()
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
                        let arg1 = ctx.args[1];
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
            let path_str = get_file_path(ctx.vm, target_id).unwrap_or_default();
            if !path_str.is_empty() {
                use std::io::Write;
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path_str)
                {
                    if ctx.args.len() >= 4 {
                        let arr_id = ctx.args[1];
                        let off = ctx.args[2] as usize;
                        let len = ctx.args[3] as usize;
                        if let Some(DalvikObject::Array {
                            data: ArrayData::Byte(bytes),
                            ..
                        }) = ctx.vm.heap.get(arr_id)
                        {
                            let end = (off + len).min(bytes.len());
                            let slice: Vec<u8> =
                                bytes[off..end].iter().map(|&b| b as u8).collect();
                            let _ = file.write_all(&slice);
                        }
                    } else if ctx.args.len() == 2 {
                        let arg1 = ctx.args[1];
                        if let Some(DalvikObject::Array {
                            data: ArrayData::Byte(bytes),
                            ..
                        }) = ctx.vm.heap.get(arg1)
                        {
                            let slice: Vec<u8> = bytes.iter().map(|&b| b as u8).collect();
                            let _ = file.write_all(&slice);
                        } else {
                            let b = arg1 as u8;
                            let _ = file.write_all(&[b]);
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
                element_type: "[B".to_string(),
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
                        element_type: "[B".to_string(),
                        data: ArrayData::Byte(cloned),
                    });
                    return Some(Ok(Some(new_id as u64)));
                }
            }
            let empty_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "[B".to_string(),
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
                (ctx.args[2] as usize, ctx.args[3] as usize)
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
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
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
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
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
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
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
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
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
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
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
            let mut stream_id = this_id;
            while let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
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
        ("java/io/Reader", "<init>") | ("java/io/Writer", "<init>") => Some(Ok(None)),
        ("java/io/InputStreamReader", "<init>") => {
            let this_id = ctx.this();
            let in_id = ctx.arg(1);
            if in_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("in".to_string(), in_id);
            }
            Some(Ok(None))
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
                let arg_id = ctx.args[1];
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
                    format_arg(ctx.vm, ctx.shorty, &ctx.args[1..])
                }
            } else {
                "".to_string()
            };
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
                let fmt_id = ctx.args[1];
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
        ("java/io/PrintWriter", "checkError") => Some(Ok(Some(0))),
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
            let text = if ctx.args.len() > 1 {
                if let Some(s) = ctx.vm.heap.get_string(ctx.args[1]) {
                    s.to_string()
                } else {
                    format_arg(ctx.vm, ctx.shorty, &ctx.args[1..])
                }
            } else {
                "".to_string()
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
        ("java/io/BufferedWriter", "<init>") => Some(Ok(None)),
        ("java/io/BufferedWriter", "write") => {
            let text = if ctx.args.len() > 1 {
                if let Some(s) = ctx.vm.heap.get_string(ctx.args[1]) {
                    s.to_string()
                } else {
                    format_arg(ctx.vm, ctx.shorty, &ctx.args[1..])
                }
            } else {
                "".to_string()
            };
            if let Some(buf) = &mut ctx.vm.stdout_buffer {
                buf.push_str(&text);
            } else {
                print!("{}", text);
            }
            Some(Ok(None))
        }
        ("java/io/BufferedWriter", "newLine") => {
            if let Some(buf) = &mut ctx.vm.stdout_buffer {
                buf.push('\n');
            } else {
                println!();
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
                ctx.vm
                    .heap
                    .get_string(str_id)
                    .map(|s| (s.as_bytes().to_vec(), pos))
            } else {
                None
            };

            if let Some((str_bytes, pos)) = state {
                if ctx.args.len() == 1 {
                    if pos < str_bytes.len() {
                        let ch = str_bytes[pos] as u64;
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
                    let len = ctx.args.get(3).copied().unwrap_or(0) as usize;
                    if len == 0 {
                        return Some(Ok(Some(0)));
                    }
                    if pos >= str_bytes.len() {
                        return Some(Ok(Some(0xffffffff)));
                    }
                    let avail = str_bytes.len() - pos;
                    let to_read = len.min(avail);
                    let mut actual = 0;
                    if let Some(DalvikObject::Array {
                        data: ArrayData::Char(dst_chars),
                        ..
                    }) = ctx.vm.heap.get_mut(dst_id)
                    {
                        let end = (off + to_read).min(dst_chars.len());
                        actual = end.saturating_sub(off);
                        for (i, &b) in str_bytes[pos..pos + actual].iter().enumerate() {
                            dst_chars[off + i] = b as u16;
                        }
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
        ("java/io/StringReader", "close") => Some(Ok(None)),
        _ => None,
    }
}
