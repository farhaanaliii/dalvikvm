pub mod file;

use crate::vm::{ArrayData, DalvikObject, NativeResource, Vm};
use super::common::{field_u32, file_not_found, format_arg, get_file_path};
use super::call::NativeCall;

pub(crate) fn resolve_wrapped_stream(vm: &Vm, this_id: u32) -> (u32, Option<u32>) {
    let mut stream_id = this_id;
    while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
        if let Some(&handle) = fields.get(crate::vm::FIELD_SOCKET_HANDLE) {
            return (stream_id, Some(handle));
        }

        if !fields.contains_key(crate::vm::FIELD_BUF)
            && let Some(&in_id) = fields.get(crate::vm::FIELD_IN)
            && in_id != 0 && in_id != stream_id {
            stream_id = in_id;
            continue;
        }

        break;
    }

    (stream_id, None)
}


// Guest override callbacks: a dex subclass of Writer, Reader,
// InputStream or OutputStream that overrides the core method must
// receive calls made through the base-class convenience methods,
// exactly as the JDK default implementations dispatch virtually.
// The native arm for the core signature itself never callbacks:
// reaching it with that signature means a super call, and the
// override was already bypassed deliberately.
fn dex_override(vm: &Vm, id: u32, name: &str, sig: &str) -> bool {
    let class_name = match vm.heap.get(id) {
        Some(DalvikObject::Instance { class_name, .. }) => *class_name,
        _ => return false,
    };
    let desc = if class_name.starts_with('L') {
        class_name.to_string()
    } else {
        format!("L{};", class_name)
    };
    if !vm.dex_files.iter().any(|dex| dex.find_class(&desc).is_some()) {
        return false;
    }
    vm.find_method(&desc, name, Some(sig)).is_some()
}

fn writer_override_write(vm: &mut Vm, id: u32, text: &str) -> Result<(), String> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let len = units.len() as u32;
    let arr_id = vm.heap.alloc(DalvikObject::Array {
        element_type: crate::vm::intern_class_name("C"),
        data: ArrayData::Char(units),
    });
    crate::interp::invoke_instance_method_sig(vm, id, "write", &[arr_id, 0, len], Some("([CII)V"))?;
    Ok(())
}

fn reader_override_read(vm: &mut Vm, id: u32, dst_id: u32, off: usize, len: usize) -> Result<i32, String> {
    if len == 0 {
        return Ok(0);
    }
    let result = crate::interp::invoke_instance_method_sig(
        vm,
        id,
        "read",
        &[dst_id, off as u32, len as u32],
        Some("([CII)I"),
    )?;
    Ok(result as u32 as i32)
}

fn input_override_read_byte(vm: &mut Vm, id: u32) -> Result<i32, String> {
    let result = crate::interp::invoke_instance_method_sig(vm, id, "read", &[], Some("()I"))?;
    Ok(result as u32 as i32)
}

fn stream_closed(vm: &Vm, id: u32) -> bool {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_CLOSED).copied().unwrap_or(0) != 0,
        _ => false,
    }
}

fn check_stream_range(off: u32, len: u32, total: usize) -> Result<(usize, usize), String> {
    if (off as i32) < 0 || (len as i32) < 0 || off as i64 + len as i64 > total as i64 {
        return Err("java.lang.IndexOutOfBoundsException".to_string());
    }

    Ok((off as usize, len as usize))
}

fn check_append_range(start: u32, end: u32, total: usize) -> Result<(usize, usize), String> {
    if (start as i32) < 0 || (end as i32) < 0 || start > end || end as usize > total {
        return Err("java.lang.IndexOutOfBoundsException".to_string());
    }

    Ok((start as usize, end as usize))
}

fn clean_class_name(vm: &Vm, id: u32) -> &'static str {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { class_name, .. }) => class_name.trim_start_matches('L').trim_end_matches(';'),
        _ => "",
    }
}

fn set_field_u32(fields: &mut crate::vm::InstanceFields, name: &str, value: u32) {
    if let Some(slot) = fields.get_mut(name) {
        *slot = value;
    } else {
        fields.insert(name.to_string(), value);
    }
}

fn is_unsupported_stream_class(clean: &str) -> bool {
    matches!(clean, "java/io/PipedInputStream" | "java/io/PipedOutputStream" | "java/io/PipedReader" | "java/io/PipedWriter" | "java/io/ObjectInputStream" | "java/io/ObjectOutputStream" | "java/util/zip/GZIPInputStream" | "java/util/zip/GZIPOutputStream" | "java/util/zip/ZipOutputStream" | "java/util/zip/InflaterInputStream" | "java/util/zip/DeflaterOutputStream" | "java/util/zip/CheckedInputStream" | "java/util/zip/CheckedOutputStream" | "java/security/DigestInputStream" | "java/security/DigestOutputStream" | "javax/crypto/CipherInputStream" | "javax/crypto/CipherOutputStream")
}

fn unsupported_stream_error(clean: &str) -> String {
    let name = if clean.is_empty() { "unknown" } else { clean };
    format!("java.io.IOException: unsupported stream type {}", name)
}

fn pushback_capacity_ok(remaining: usize, adding: usize, capacity: usize) -> bool {
    remaining.saturating_add(adding) <= capacity
}

fn pb_remaining(vm: &Vm, fields: &crate::vm::InstanceFields) -> usize {
    let pb_id = fields.get("pb_buf").copied().unwrap_or(0);
    let pb_pos = fields.get("pb_pos").copied().unwrap_or(0) as usize;

    match vm.heap.get(pb_id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => bytes.len().saturating_sub(pb_pos),
        _ => 0,
    }
}

fn check_node_open(vm: &Vm, id: u32) -> Result<&'static str, String> {
    let clean = clean_class_name(vm, id);
    if stream_closed(vm, id) && clean != "java/io/ByteArrayInputStream" && clean != "java/io/ByteArrayOutputStream" && clean != "java/io/StringWriter" {
        return Err("java.io.IOException: Stream closed".to_string());
    }

    Ok(clean)
}

// Zip entry streams carry the central reader in a native resource;
// every generic stream path reads through it in bounded chunks, so
// a large entry never materialises behind a wrapper either.
enum ZipStreamRef {
    Entry(std::sync::Arc<std::sync::Mutex<crate::vm::ZipEntryReader>>),
    Input(std::sync::Arc<std::sync::Mutex<crate::vm::ZipInputState>>),
}

fn zip_stream_ref(vm: &Vm, id: u32) -> Option<ZipStreamRef> {
    let fields = match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields,
        _ => return None,
    };
    if let Some(&native_id) = fields.get("zipStream")
        && let Some(DalvikObject::Native(NativeResource::ZipStream(reader))) = vm.heap.get(native_id) {
        return Some(ZipStreamRef::Entry(reader.clone()));
    }
    if let Some(&native_id) = fields.get("zipInput")
        && let Some(DalvikObject::Native(NativeResource::ZipInput(state))) = vm.heap.get(native_id) {
        return Some(ZipStreamRef::Input(state.clone()));
    }
    None
}

// Guest code wraps entry streams (BufferedInputStream over a
// classpath jar entry is the common shape), so the reader is found
// by walking the wrapper chain, not only on the stream itself. A
// wrapper holding buffered or pushed-back bytes must drain those
// first, so the walk stops there and the buffered paths serve them.
fn zip_stream_in_chain(vm: &Vm, id: u32) -> Option<ZipStreamRef> {
    // Common shape first: one wrapper directly over the entry
    // stream with nothing buffered. The full walk below keeps
    // the buffered and pushed-back semantics for every other
    // chain, so this only skips field lookups, never checks.
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(id)
        && fields.get("zipStream").is_none()
        && fields.get("zipInput").is_none()
        && let Some(&next) = fields.get(crate::vm::FIELD_IN)
        && next != 0
        && next != id
        && let Some(reader) = zip_stream_ref(vm, next)
    {
        let pos = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0);
        let count = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0);
        if pos >= count && fields.get("pb_buf").is_none() {
            return Some(reader);
        }
    }
    let mut cur = id;
    for _ in 0..64 {
        if let Some(reader) = zip_stream_ref(vm, cur) {
            return Some(reader);
        }
        let fields = match vm.heap.get(cur) {
            Some(DalvikObject::Instance { fields, .. }) => fields,
            _ => return None,
        };
        let buffered = match fields.get(crate::vm::FIELD_BUF) {
            Some(&buf_id) => {
                let pos = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize;
                let count = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize;
                matches!(vm.heap.get(buf_id), Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) if pos < count.min(bytes.len()))
            }
            None => false,
        };
        let pushed_back = match fields.get("pb_buf") {
            Some(&pb_id) => {
                let pb_pos = fields.get("pb_pos").copied().unwrap_or(0) as usize;
                matches!(vm.heap.get(pb_id), Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) if pb_pos < bytes.len())
            }
            None => false,
        };
        if buffered || pushed_back {
            return None;
        }
        let next = fields.get(crate::vm::FIELD_IN).copied().unwrap_or(0);
        if next == 0 || next == cur {
            return None;
        }
        cur = next;
    }
    None
}

pub(crate) fn read_zip_stream_chunk(vm: &Vm, id: u32, out: &mut [u8]) -> Option<Result<usize, String>> {
    let result = match zip_stream_in_chain(vm, id)? {
        ZipStreamRef::Entry(reader) => reader.lock().unwrap().read(out),
        ZipStreamRef::Input(state) => match state.lock().unwrap().current.as_mut() {
            Some(reader) => reader.read(out),
            None => Ok(0),
        },
    };
    Some(result.map_err(|e| format!("java.util.zip.ZipException: {}", e)))
}

fn zip_stream_remaining(vm: &Vm, id: u32) -> Option<u64> {
    Some(match zip_stream_in_chain(vm, id)? {
        ZipStreamRef::Entry(reader) => reader.lock().unwrap().remaining(),
        ZipStreamRef::Input(state) => state.lock().unwrap().current.as_ref().map(|reader| reader.remaining()).unwrap_or(0),
    })
}

fn skip_zip_stream(vm: &Vm, id: u32, count: u64) -> Option<Result<u64, String>> {
    let result = match zip_stream_ref(vm, id)? {
        ZipStreamRef::Entry(reader) => reader.lock().unwrap().skip(count),
        ZipStreamRef::Input(state) => match state.lock().unwrap().current.as_mut() {
            Some(reader) => reader.skip(count),
            None => Ok(0),
        },
    };
    Some(result.map_err(|e| format!("java.util.zip.ZipException: {}", e)))
}

pub(crate) fn close_zip_stream(vm: &Vm, id: u32) {
    match zip_stream_ref(vm, id) {
        Some(ZipStreamRef::Entry(reader)) => reader.lock().unwrap().release(),
        Some(ZipStreamRef::Input(state)) => {
            let mut state = state.lock().unwrap();
            state.current = None;
            let _ = std::fs::remove_file(&state.spool);
        }
        None => {}
    }
}

// Bounded chunk read from any guest stream, for spooling and other
// consumers that must not pull byte by byte or materialise whole.
pub(crate) fn read_stream_chunk(vm: &mut Vm, id: u32, out: &mut [u8]) -> Result<usize, String> {
    if let Some(result) = read_zip_stream_chunk(vm, id, out) {
        return result;
    }
    if let Ok(Some((cur, buf_id, pos, count))) = resolve_buf_stream(vm, id) {
        let bytes = match vm.heap.get(buf_id) {
            Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => {
                let total = count.min(bytes.len());
                let start = pos.min(total);
                let take = out.len().min(total - start);
                for i in 0..take {
                    out[i] = bytes[start + i] as u8;
                }
                take
            }
            _ => 0,
        };
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
            set_field_u32(fields, crate::vm::FIELD_POS, (pos + bytes) as u32);
        }
        return Ok(bytes);
    }
    let mut n = 0usize;
    while n < out.len() {
        match read_stream_byte(vm, id)? {
            Some(b) if b >= 0 => {
                out[n] = b as u8;
                n += 1;
            }
            _ => break,
        }
    }
    Ok(n)
}

pub(crate) fn read_stream_byte(vm: &mut Vm, id: u32) -> Result<Option<i32>, String> {
    if id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    if clean_class_name(vm, id) == "java/io/SequenceInputStream" {
        if stream_closed(vm, id) {
            return Ok(Some(-1));
        }

        let (cur_in, second, switched) = match vm.heap.get(id) {
            Some(DalvikObject::Instance { fields, .. }) => (fields.get(crate::vm::FIELD_IN).copied().unwrap_or(0), fields.get("in2").copied().unwrap_or(0), fields.get("switched").copied().unwrap_or(0)),
            _ => (0, 0, 0),
        };

        if cur_in != 0 {
            match read_stream_byte(vm, cur_in)? {
                Some(b) if b >= 0 => return Ok(Some(b)),
                _ => {}
            }
        }

        if switched == 0 && second != 0 {
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
                fields.insert(crate::vm::FIELD_IN.to_string(), second);
                fields.insert("switched".to_string(), 1);
            }

            return read_stream_byte(vm, second);
        }

        return Ok(Some(-1));
    }

    // System.in is the host standard input, marked at VM creation.
    // Reading it is a plain host read, one byte at a time so a later
    // Console line read sees the bytes this read did not consume.
    if matches!(vm.heap.get(id), Some(DalvikObject::Instance { fields, .. }) if fields.get("stdin").copied().unwrap_or(0) != 0) {
        if stream_closed(vm, id) {
            return Ok(Some(-1));
        }
        use std::io::Read;
        let mut byte = [0u8; 1];
        return match std::io::stdin().read(&mut byte) {
            Ok(0) => Ok(Some(-1)),
            Ok(_) => Ok(Some(byte[0] as i32)),
            Err(e) => Err(format!("java.io.IOException: {}", e)),
        };
    }

    let mut cur = id;
    for _ in 0..64 {
        let clean = check_node_open(vm, cur)?;
        if is_unsupported_stream_class(clean) {
            return Err(unsupported_stream_error(clean));
        }

        if !matches!(vm.heap.get(cur), Some(DalvikObject::Instance { .. })) {
            return Err(unsupported_stream_error(clean));
        }
        let (buf_id, pos, count, pb, socket_handle, has_buf) = match vm.heap.get(cur) {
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

                (fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0), fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize, fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize, pb, fields.get(crate::vm::FIELD_SOCKET_HANDLE).copied(), fields.contains_key(crate::vm::FIELD_BUF))
            }
            _ => return Err(unsupported_stream_error(clean)),
        };

        if let Some((pb_id, pb_pos, byte)) = pb {
            let _ = pb_id;
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
                set_field_u32(fields, "pb_pos", (pb_pos + 1) as u32);
            }

            return Ok(Some(byte as i32));
        }

        if let Some(handle) = socket_handle {
            let args = vec![cur];
            return match crate::native::net::read_socket_stream(vm, handle, &args)? {
                Some(0xffffffff) => Ok(Some(-1)),
                Some(v) => Ok(Some(v as i32)),
                None => Err("java.io.IOException: Socket is closed".to_string()),
            };
        }

        let mut zip_byte = [0u8; 1];
        if let Some(result) = read_zip_stream_chunk(vm, cur, &mut zip_byte) {
            return match result? {
                0 => Ok(Some(-1)),
                _ => Ok(Some(zip_byte[0] as i32)),
            };
        }

        if has_buf {
            if buf_id == 0 {
                return Err(unsupported_stream_error(clean));
            }
            let byte = match vm.heap.get(buf_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => {
                    let total = count.min(bytes.len());
                    if pos < total {
                        Some(bytes[pos] as u8)
                    } else {
                        None
                    }
                }
                _ => return Err(unsupported_stream_error(clean)),
            };

            return match byte {
                Some(b) => {
                    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
                        set_field_u32(fields, crate::vm::FIELD_POS, (pos + 1) as u32);
                    }

                    Ok(Some(b as i32))
                }
                None => Ok(Some(-1)),
            };
        }

        let next = match vm.heap.get(cur) {
            Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_IN).copied().unwrap_or(0),
            _ => 0,
        };

        if next == 0 {
            if matches!(clean, "java/io/FilterInputStream" | "java/io/BufferedInputStream" | "java/io/DataInputStream" | "java/io/PushbackInputStream") {
                return Err("java.lang.NullPointerException".to_string());
            }

            return Err(unsupported_stream_error(clean));
        }

        if next == cur {
            return Err(unsupported_stream_error(clean));
        }

        cur = next;
    }

    Err("java.io.IOException: unsupported stream type (wrapper cycle)".to_string())
}

fn available_stream(vm: &Vm, id: u32) -> Result<u64, String> {
    if id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    if clean_class_name(vm, id) == "java/io/SequenceInputStream" {
        if stream_closed(vm, id) {
            return Ok(0);
        }

        let cur_in = match vm.heap.get(id) {
            Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_IN).copied().unwrap_or(0),
            _ => 0,
        };

        if cur_in == 0 {
            return Ok(0);
        }

        return available_stream(vm, cur_in);
    }

    let mut total = 0u64;
    let mut cur = id;
    for _ in 0..64 {
        check_node_open(vm, cur)?;
        let (pb, buf_id, pos, count, next, socket) = match vm.heap.get(cur) {
            Some(DalvikObject::Instance { fields, .. }) => (pb_remaining(vm, fields), fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0), fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize, fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize, fields.get(crate::vm::FIELD_IN).copied().unwrap_or(0), fields.contains_key(crate::vm::FIELD_SOCKET_HANDLE)),
            _ => return Ok(total),
        };

        total += pb as u64;
        if socket {
            return Ok(total);
        }
        if let Some(remaining) = zip_stream_remaining(vm, cur) {
            return Ok(total + remaining);
        }

        if buf_id != 0 {
            if let Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) = vm.heap.get(buf_id) {
                total += count.min(bytes.len()).saturating_sub(pos) as u64;
            }

            return Ok(total);
        }

        if next == 0 || next == cur {
            return Ok(total);
        }

        cur = next;
    }

    Ok(total)
}

fn skip_stream(vm: &mut Vm, id: u32, n: i64) -> Result<u64, String> {
    if id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    if clean_class_name(vm, id) == "java/io/SequenceInputStream" && stream_closed(vm, id) {
        return Ok(0);
    }

    check_node_open(vm, id)?;
    if n <= 0 {
        return Ok(0);
    }

    if clean_class_name(vm, id) == "java/io/SequenceInputStream" {
        let cur_in = match vm.heap.get(id) {
            Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_IN).copied().unwrap_or(0),
            _ => 0,
        };

        if cur_in == 0 {
            return Ok(0);
        }

        return skip_stream(vm, cur_in, n);
    }

    let mut remaining = n as u64;
    let mut skipped = 0u64;
    let mut cur = id;
    for _ in 0..64 {
        check_node_open(vm, cur)?;
        let (pb_id, pb_pos, pb_len, buf_id, pos, count, next, socket) = match vm.heap.get(cur) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let pb_id = fields.get("pb_buf").copied().unwrap_or(0);
                let pb_len = match vm.heap.get(pb_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => bytes.len(),
                    _ => 0,
                };

                (pb_id, fields.get("pb_pos").copied().unwrap_or(0) as usize, pb_len, fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0), fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize, fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize, fields.get(crate::vm::FIELD_IN).copied().unwrap_or(0), fields.contains_key(crate::vm::FIELD_SOCKET_HANDLE))
            }
            _ => return Ok(skipped),
        };

        if pb_id != 0 && remaining > 0 {
            let avail = pb_len.saturating_sub(pb_pos) as u64;
            let take = remaining.min(avail);
            if take > 0 {
                if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
                    set_field_u32(fields, "pb_pos", (pb_pos as u64 + take) as u32);
                }

                skipped += take;
                remaining -= take;
            }
        }

        if remaining == 0 || socket {
            return Ok(skipped);
        }

        if let Some(result) = skip_zip_stream(vm, cur, remaining) {
            return Ok(skipped + result?);
        }

        if buf_id != 0 {
            if let Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) = vm.heap.get(buf_id) {
                let avail = count.min(bytes.len()).saturating_sub(pos) as u64;
                let take = remaining.min(avail);
                if take > 0 {
                    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
                        set_field_u32(fields, crate::vm::FIELD_POS, (pos as u64 + take) as u32);
                    }

                    skipped += take;
                }
            }

            return Ok(skipped);
        }

        if next == 0 || next == cur {
            return Ok(skipped);
        }

        cur = next;
    }

    Ok(skipped)
}

// Throwing write path shared by streams and writers. PrintStream and
// PrintWriter callers catch the error and set their trouble flag
// instead, matching the JDK split.
#[derive(Clone, Copy)]
enum WriteSource<'a> {
    Bytes(&'a [u8]),
    Array { id: u32, off: usize, len: usize },
}

impl WriteSource<'_> {
    fn len(&self) -> usize {
        match self {
            WriteSource::Bytes(bytes) => bytes.len(),
            WriteSource::Array { len, .. } => *len,
        }
    }

    fn materialize(&self, vm: &Vm) -> Vec<u8> {
        match self {
            WriteSource::Bytes(bytes) => bytes.to_vec(),
            WriteSource::Array { id, off, len } => match vm.heap.get(*id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b[*off..*off + *len].iter().map(|&x| x as u8).collect(),
                _ => Vec::new(),
            },
        }
    }
}

pub(crate) fn write_stream_bytes(vm: &mut Vm, id: u32, bytes: &[u8]) -> Result<(), String> {
    write_stream_source(vm, id, WriteSource::Bytes(bytes))
}

fn write_stream_source(vm: &mut Vm, id: u32, source: WriteSource) -> Result<(), String> {
    if id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    let mut cur = id;
    for _ in 0..64 {
        let clean = check_node_open(vm, cur)?;
        if is_unsupported_stream_class(clean) {
            return Err(unsupported_stream_error(clean));
        }

        let action = match vm.heap.get(cur) {
            Some(DalvikObject::Instance { fields, .. }) => {
                if let Some(&handle) = fields.get(crate::vm::FIELD_SOCKET_HANDLE) {
                    (0, handle)
                } else if clean == "java/io/PrintStream" && !fields.contains_key(crate::vm::FIELD_OUT) && !fields.contains_key(crate::vm::FIELD_PATH) {
                    (4, fields.get(crate::vm::FIELD_IS_ERR).copied().unwrap_or(0))
                } else if let Some(&buf_id) = fields.get(crate::vm::FIELD_BUF) {
                    match vm.heap.get(buf_id) {
                        Some(DalvikObject::Array { data: ArrayData::Byte(_), .. }) => (1, buf_id),
                        _ => (3, fields.get(crate::vm::FIELD_OUT).copied().unwrap_or(0)),
                    }
                } else if let Some(path) = get_file_path(vm, cur) {
                    if !path.is_empty() {
                        (2, 0)
                    } else {
                        (3, fields.get(crate::vm::FIELD_OUT).copied().unwrap_or(0))
                    }
                } else {
                    (3, fields.get(crate::vm::FIELD_OUT).copied().unwrap_or(0))
                }
            }
            _ => return Err(unsupported_stream_error(clean)),
        };

        match action {
            (0, handle) => {
                let args = match source {
                    WriteSource::Array { id: arr_id, off, len } => vec![0, arr_id, off as u32, len as u32],
                    WriteSource::Bytes(bytes) => {
                        let arr_id = vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("B"), data: ArrayData::Byte(bytes.iter().map(|&b| b as i8).collect()) });
                        vec![0, arr_id, 0, bytes.len() as u32]
                    }
                };
                crate::native::net::write_socket_stream(vm, handle, &args)?;

                return Ok(());
            }

            (1, buf_id) => {
                let count = match vm.heap.get(cur) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize,
                    _ => 0,
                };

                let mut new_len = 0;
                match source {
                    WriteSource::Array { id: src_id, off, len } if src_id != buf_id => {
                        let base = match vm.heap.get_mut(buf_id) {
                            Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) => {
                                let base = count.min(dst.len());
                                dst.truncate(base);
                                dst.resize(base + len, 0);
                                Some(base)
                            }
                            _ => None,
                        };

                        if let Some(base) = base {
                            vm.heap.copy_byte_range(src_id, off, buf_id, base, len);
                            new_len = (base + len) as u32;
                        }
                    }
                    _ => {
                        let bytes = source.materialize(vm);
                        if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = vm.heap.get_mut(buf_id) {
                            dst.truncate(count.min(dst.len()));
                            // SAFETY: i8 and u8 have the same size, alignment, and valid bit patterns; the cast only reinterprets the source bytes for the copy.
                            let signed: &[i8] = unsafe { std::slice::from_raw_parts(bytes.as_ptr() as *const i8, bytes.len()) };
                            dst.extend_from_slice(signed);
                            new_len = dst.len() as u32;
                        }
                    }
                }

                if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
                    set_field_u32(fields, crate::vm::FIELD_COUNT, new_len);
                }

                return Ok(());
            }

            (2, _) => {
                let path = get_file_path(vm, cur).unwrap_or_default();
                use std::io::Write;

                let bytes = source.materialize(vm);
                let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| format!("java.io.IOException: {}: {}", path, e))?;
                f.write_all(&bytes).map_err(|e| format!("java.io.IOException: {}: {}", path, e))?;

                return Ok(());
            }

            (4, is_err) => {
                use std::io::Write;

                let bytes = source.materialize(vm);
                if let Some(buf) = &mut vm.stdout_buffer {
                    buf.push_str(&String::from_utf8_lossy(&bytes));
                } else if is_err == 1 {
                    std::io::stderr().write_all(&bytes).and_then(|_| std::io::stderr().flush()).map_err(|e| format!("java.io.IOException: {}", e))?;
                } else {
                    std::io::stdout().write_all(&bytes).and_then(|_| std::io::stdout().flush()).map_err(|e| format!("java.io.IOException: {}", e))?;
                }

                return Ok(());
            }

            (3, next) => {
                if next == 0 {
                    if source.len() == 0 && !matches!(clean, "java/io/FilterOutputStream" | "java/io/BufferedOutputStream" | "java/io/DataOutputStream") {
                        return Ok(());
                    }

                    if matches!(clean, "java/io/FilterOutputStream" | "java/io/BufferedOutputStream" | "java/io/DataOutputStream") {
                        return Err("java.lang.NullPointerException".to_string());
                    }

                    return Err(unsupported_stream_error(clean));
                }

                if next == cur {
                    return Err(unsupported_stream_error(clean));
                }

                cur = next;
            }
            _ => return Err(unsupported_stream_error(clean)),
        }
    }

    Err("java.io.IOException: unsupported stream type (wrapper cycle)".to_string())
}

fn flush_stream(vm: &mut Vm, id: u32) -> Result<(), String> {
    if id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    let mut cur = id;
    for _ in 0..64 {
        let clean = check_node_open(vm, cur)?;
        if is_unsupported_stream_class(clean) {
            return Err(unsupported_stream_error(clean));
        }

        let (handle, next, has_buf, path, is_err) = match vm.heap.get(cur) {
            Some(DalvikObject::Instance { fields, .. }) => (fields.get(crate::vm::FIELD_SOCKET_HANDLE).copied(), fields.get(crate::vm::FIELD_OUT).copied().unwrap_or(0), fields.contains_key(crate::vm::FIELD_BUF), get_file_path(vm, cur).unwrap_or_default(), fields.get(crate::vm::FIELD_IS_ERR).copied().unwrap_or(0)),
            _ => return Err(unsupported_stream_error(clean)),
        };

        if let Some(handle) = handle {
            return crate::native::net::flush_socket_stream(handle);
        }

        if clean == "java/io/ByteArrayOutputStream" || clean == "java/io/StringWriter" || has_buf || !path.is_empty() {
            return Ok(());
        }

        if clean == "java/io/PrintStream" && next == 0 {
            use std::io::Write;

            if vm.stdout_buffer.is_some() {
                return Ok(());
            }

            return if is_err == 1 { std::io::stderr().flush() } else { std::io::stdout().flush() }.map_err(|e| format!("java.io.IOException: {}", e));
        }

        if next == 0 || next == cur {
            if matches!(clean, "java/io/OutputStream" | "java/io/Writer") {
                return Ok(());
            }

            return Err(unsupported_stream_error(clean));
        }

        cur = next;
    }

    Err("java.io.IOException: unsupported stream type (wrapper cycle)".to_string())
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

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(id)
        && let Some(&value_id) = fields.get(crate::vm::FIELD_VALUE)
        && let Some(s) = vm.heap.get_string(value_id) {
        return s.to_string();
    }

    if let Ok(s_id) = crate::interp::invoke_instance_method(vm, id, crate::vm::METHOD_TO_STRING, &[])
        && let Some(s) = vm.heap.get_string(s_id as u32) {
        return s.to_string();
    }

    String::new()
}

fn deliver_text(vm: &mut Vm, id: u32, text: &str) -> Result<(), String> {
    if id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    let mut cur = id;
    for _ in 0..64 {
        let node_clean = check_node_open(vm, cur)?;
        if is_unsupported_stream_class(node_clean) {
            return Err(unsupported_stream_error(node_clean));
        }
        let step = match vm.heap.get(cur) {
            Some(DalvikObject::Instance { class_name, fields }) => {
                let clean = class_name.trim_start_matches('L').trim_end_matches(';');

                if clean == "java/io/StringWriter" {
                    (1, fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0), String::new())
                } else if (clean == "java/io/PrintWriter" || clean == "java/io/PrintStream") && fields.contains_key(crate::vm::FIELD_PATH) && !fields.contains_key(crate::vm::FIELD_OUT) {
                    (4, cur, "UTF8".to_string())
                } else if clean == "java/io/OutputStreamWriter" || clean == "java/io/FileWriter" {
                    let charset = fields.get(crate::vm::FIELD_CHARSET).copied().unwrap_or(0);
                    let charset_name = if charset != 0 { vm.heap.get_string(charset).map(|s| s.to_string()).unwrap_or_default() } else { String::new() };

                    if let Some(&out_id) = fields.get(crate::vm::FIELD_OUT) {
                        (2, out_id, charset_name)
                    } else {
                        (4, cur, charset_name)
                    }
                } else if clean == "java/io/PrintStream" {
                    if let Some(&out_id) = fields.get(crate::vm::FIELD_OUT) {
                        (3, out_id, String::new())
                    } else {
                        (5, if fields.get(crate::vm::FIELD_IS_ERR).copied().unwrap_or(0) == 1 { 1 } else { 0 }, String::new())
                    }
                } else if let Some(&out_id) = fields.get(crate::vm::FIELD_OUT) {
                    (3, out_id, String::new())
                } else if fields.contains_key(crate::vm::FIELD_BUF) {
                    (1, fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0), String::new())
                } else {
                    (0, 0, String::new())
                }
            }
            _ => (0, 0, String::new()),
        };

        match step {
            (1, buf_id, _) => {
                if buf_id == 0 && node_clean == "java/io/StringWriter" {
                    let new_id = vm.heap.alloc_string(text);
                    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
                        fields.insert(crate::vm::FIELD_BUF.to_string(), new_id);
                    }

                    return Ok(());
                }

                if vm.heap.get(buf_id).map(|o| matches!(o, DalvikObject::String(_))).unwrap_or(false) {
                    let mut prev = vm.heap.get_string(buf_id).unwrap_or("").to_string();
                    prev.push_str(text);
                    let new_id = vm.heap.alloc_string(&prev);

                    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
                        fields.insert(crate::vm::FIELD_BUF.to_string(), new_id);
                    }

                    return Ok(());
                }

                let count = match vm.heap.get(cur) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize,
                    _ => 0,
                };

                match vm.heap.get_mut(buf_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) => {
                        dst.truncate(count.min(dst.len()));
                        dst.extend(text.as_bytes().iter().map(|&b| b as i8));
                        let new_len = dst.len() as u32;

                        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
                            fields.insert(crate::vm::FIELD_COUNT.to_string(), new_len);
                        }

                        return Ok(());
                    }
                    Some(DalvikObject::Array { data: ArrayData::Char(dst), .. }) => {
                        dst.truncate(count.min(dst.len()));
                        dst.extend(text.encode_utf16());
                        let new_len = dst.len() as u32;

                        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
                            fields.insert(crate::vm::FIELD_COUNT.to_string(), new_len);
                        }

                        return Ok(());
                    }
                    _ => return Err(unsupported_stream_error(node_clean)),
                }
            }

            (2, out_id, charset_name) => {
                let bytes = encode_text(text, &charset_name);
                return write_stream_bytes(vm, out_id, &bytes);
            }

            (3, next, _) => {
                if next == 0 {
                    return Err("java.lang.NullPointerException".to_string());
                }

                if next == cur {
                    return Err(unsupported_stream_error(node_clean));
                }

                cur = next;
            }

            (4, self_id, charset_name) => {
                let bytes = encode_text(text, &charset_name);
                if get_file_path(vm, self_id).map(|p| !p.is_empty()).unwrap_or(false) {
                    return write_stream_bytes(vm, self_id, &bytes);
                }

                return Err(unsupported_stream_error(node_clean));
            }

            (5, is_err, _) => {
                use std::io::Write;

                if let Some(buf) = &mut vm.stdout_buffer {
                    buf.push_str(text);
                } else if is_err == 1 {
                    std::io::stderr().write_all(text.as_bytes()).and_then(|_| std::io::stderr().flush()).map_err(|e| format!("java.io.IOException: {}", e))?;
                } else {
                    std::io::stdout().write_all(text.as_bytes()).and_then(|_| std::io::stdout().flush()).map_err(|e| format!("java.io.IOException: {}", e))?;
                }

                return Ok(());
            }
            _ => return Err(unsupported_stream_error(node_clean)),
        }
    }

    Err("java.io.IOException: unsupported stream type (wrapper cycle)".to_string())
}

pub(crate) fn parse_byte_arg(ctx: &NativeCall) -> Result<Vec<u8>, String> {
    if ctx.args.len() >= 4 {
        let arr_id = ctx.arg(1);
        let total = match ctx.vm.heap.get(arr_id) {
            Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
            _ => return Err("java.lang.NullPointerException".to_string()),
        };

        let (off, len) = check_stream_range(ctx.arg(2), ctx.arg(3), total)?;
        return match ctx.vm.heap.get(arr_id) {
            Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => Ok(b[off..off + len].iter().map(|&x| x as u8).collect()),
            _ => Err("java.lang.NullPointerException".to_string()),
        };
    }

    if ctx.args.len() == 2 {
        let arr_id = ctx.arg(1);
        let wants_array = ctx.sig.map(|s| s.contains("[B")).unwrap_or(false) || ctx.shorty.contains("[B") || ctx.shorty.contains('L');
        let wants_int = ctx.sig == Some("(I)V") || ctx.shorty == "VI" || ctx.shorty == "II";
        if wants_array || (!wants_int && matches!(ctx.vm.heap.get(arr_id), Some(DalvikObject::Array { data: ArrayData::Byte(_), .. }))) {
            return match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => Ok(b.iter().map(|&x| x as u8).collect()),
                _ => Err("java.lang.NullPointerException".to_string()),
            };
        }

        return Ok(vec![arr_id as u8]);
    }

    Err("java.lang.UnsupportedOperationException".to_string())
}

enum ByteArg {
    One(u8),
    Array { id: u32, off: usize, len: usize },
}

fn parse_byte_arg_source(ctx: &NativeCall) -> Result<ByteArg, String> {
    if ctx.args.len() >= 4 {
        let arr_id = ctx.arg(1);
        let total = match ctx.vm.heap.get(arr_id) {
            Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
            _ => return Err("java.lang.NullPointerException".to_string()),
        };

        let (off, len) = check_stream_range(ctx.arg(2), ctx.arg(3), total)?;
        return Ok(ByteArg::Array { id: arr_id, off, len });
    }

    if ctx.args.len() == 2 {
        let arr_id = ctx.arg(1);
        let wants_array = ctx.sig.map(|s| s.contains("[B")).unwrap_or(false) || ctx.shorty.contains("[B") || ctx.shorty.contains('L');
        let wants_int = ctx.sig == Some("(I)V") || ctx.shorty == "VI" || ctx.shorty == "II";
        if wants_array || (!wants_int && matches!(ctx.vm.heap.get(arr_id), Some(DalvikObject::Array { data: ArrayData::Byte(_), .. }))) {
            return match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => Ok(ByteArg::Array { id: arr_id, off: 0, len: b.len() }),
                _ => Err("java.lang.NullPointerException".to_string()),
            };
        }

        return Ok(ByteArg::One(arr_id as u8));
    }

    Err("java.lang.UnsupportedOperationException".to_string())
}

fn write_stream_byte_arg(vm: &mut Vm, id: u32, arg: ByteArg) -> Result<(), String> {
    match arg {
        ByteArg::One(byte) => write_stream_bytes(vm, id, &[byte]),
        ByteArg::Array { id: arr_id, off, len } => write_stream_source(vm, id, WriteSource::Array { id: arr_id, off, len }),
    }
}

fn writer_text(ctx: &NativeCall) -> Result<String, String> {
    match ctx.sig {
        Some("(I)V") => return Ok(char::from_u32(ctx.arg(1)).map(|c| c.to_string()).unwrap_or_default()),
        Some("([C)V") => {
            return match ctx.vm.heap.get(ctx.arg(1)) {
                Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => Ok(String::from_utf16_lossy(chars)),
                _ => Err("java.lang.NullPointerException".to_string()),
            };
        }
        Some("([CII)V") => {
            let total = match ctx.vm.heap.get(ctx.arg(1)) {
                Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => chars.len(),
                _ => return Err("java.lang.NullPointerException".to_string()),
            };

            let (off, len) = check_stream_range(ctx.arg(2), ctx.arg(3), total)?;
            return match ctx.vm.heap.get(ctx.arg(1)) {
                Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => Ok(String::from_utf16_lossy(&chars[off..off + len])),
                _ => Err("java.lang.NullPointerException".to_string()),
            };
        }
        Some("(Ljava/lang/String;)V") => {
            return ctx.vm.heap.get_string(ctx.arg(1)).map(|s| s.to_string()).ok_or_else(|| "java.lang.NullPointerException".to_string());
        }
        Some("(Ljava/lang/String;II)V") => {
            let s = ctx.vm.heap.get_string(ctx.arg(1)).map(|s| s.to_string()).ok_or_else(|| "java.lang.NullPointerException".to_string())?;
            let units: Vec<u16> = s.encode_utf16().collect();
            let (off, len) = check_stream_range(ctx.arg(2), ctx.arg(3), units.len())?;

            return Ok(String::from_utf16_lossy(&units[off..off + len]));
        }
        _ => {}
    }

    if ctx.args.len() >= 4 {
        if let Some(s) = ctx.vm.heap.get_string(ctx.arg(1)) {
            let units: Vec<u16> = s.encode_utf16().collect();
            let (off, len) = check_stream_range(ctx.arg(2), ctx.arg(3), units.len())?;

            return Ok(String::from_utf16_lossy(&units[off..off + len]));
        }

        let total = match ctx.vm.heap.get(ctx.arg(1)) {
            Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => chars.len(),
            _ => return Err("java.lang.NullPointerException".to_string()),
        };

        let (off, len) = check_stream_range(ctx.arg(2), ctx.arg(3), total)?;
        return match ctx.vm.heap.get(ctx.arg(1)) {
            Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) => Ok(String::from_utf16_lossy(&chars[off..off + len])),
            _ => Err("java.lang.NullPointerException".to_string()),
        };
    }

    if let Some(s) = ctx.vm.heap.get_string(ctx.arg(1)) {
        return Ok(s.to_string());
    }

    if let Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) = ctx.vm.heap.get(ctx.arg(1)) {
        return Ok(String::from_utf16_lossy(chars));
    }

    if ctx.shorty == "VI" || ctx.sig == Some("(I)V") {
        return Ok(char::from_u32(ctx.arg(1)).map(|c| c.to_string()).unwrap_or_default());
    }

    if ctx.arg(1) == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    Ok(format_arg(ctx.vm, ctx.shorty, ctx.rest_args(1)))
}

fn append_subsequence_text(ctx: &mut NativeCall) -> Result<String, String> {
    let full = char_sequence_text(ctx.vm, ctx.arg(1));
    let units: Vec<u16> = full.encode_utf16().collect();
    let (start, end) = check_append_range(ctx.arg(2), ctx.arg(3), units.len()).map_err(|e| {
        let string_backed = ctx.arg(1) == 0 || ctx.vm.heap.get_string(ctx.arg(1)).is_some() || matches!(clean_class_name(ctx.vm, ctx.arg(1)), "java/lang/StringBuilder" | "java/lang/StringBuffer");

        if string_backed {
            "java.lang.StringIndexOutOfBoundsException".to_string()
        } else {
            e
        }
    })?;

    Ok(String::from_utf16_lossy(&units[start..end]))
}

fn append_text(ctx: &mut NativeCall) -> Result<String, String> {
    match ctx.sig {
        Some(s) if s.starts_with("(C)") => Ok(char::from_u32(ctx.arg(1)).map(|c| c.to_string()).unwrap_or_default()),
        Some(s) if s.contains("CharSequence;II") => append_subsequence_text(ctx),
        _ => {
            if ctx.args.len() >= 4 {
                append_subsequence_text(ctx)
            } else if ctx.shorty.contains('C') && ctx.args.len() == 2 && ctx.vm.heap.get_string(ctx.arg(1)).is_none() && !matches!(ctx.vm.heap.get(ctx.arg(1)), Some(DalvikObject::Instance { .. })) {
                Ok(char::from_u32(ctx.arg(1)).map(|c| c.to_string()).unwrap_or_default())
            } else {
                Ok(char_sequence_text(ctx.vm, ctx.arg(1)))
            }
        }
    }
}

fn set_trouble(ctx: &mut NativeCall, this_id: u32) {
    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
        fields.insert("trouble".to_string(), 1);
    }
}

fn dos_write(ctx: &mut NativeCall, bytes: &[u8]) -> Result<(), String> {
    dos_write_source(ctx, WriteSource::Bytes(bytes))
}

fn dos_write_byte_arg(ctx: &mut NativeCall, arg: ByteArg) -> Result<(), String> {
    match arg {
        ByteArg::One(byte) => dos_write(ctx, &[byte]),
        ByteArg::Array { id, off, len } => dos_write_source(ctx, WriteSource::Array { id, off, len }),
    }
}

fn dos_write_source(ctx: &mut NativeCall, source: WriteSource) -> Result<(), String> {
    let this_id = ctx.this();
    check_node_open(ctx.vm, this_id)?;
    let out_id = match ctx.vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_OUT).copied().unwrap_or(0),
        _ => 0,
    };

    write_stream_source(ctx.vm, out_id, source)?;

    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
        let size = fields.get("size").copied().unwrap_or(0);
        set_field_u32(fields, "size", size + source.len() as u32);
    }

    Ok(())
}

fn write_utf_bytes(text: &str) -> Result<Vec<u8>, String> {
    let encoded = encode_mutf8(text);
    if encoded.len() > 65535 {
        return Err("java.io.UTFDataFormatException: encoded string too long".to_string());
    }

    let mut bytes = Vec::with_capacity(encoded.len() + 2);
    bytes.extend_from_slice(&(encoded.len() as u16).to_be_bytes());
    bytes.extend_from_slice(&encoded);

    Ok(bytes)
}

fn isr_fill(ctx: &mut NativeCall, this_id: u32) -> Result<(u32, usize, usize), String> {
    let (units_id, dpos, eof, in_id, charset_name, own_buf) = match ctx.vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let cs = fields.get(crate::vm::FIELD_CHARSET).copied().unwrap_or(0);
            (fields.get("units").copied().unwrap_or(0), fields.get("dpos").copied().unwrap_or(0) as usize, fields.get("eof").copied().unwrap_or(0), fields.get(crate::vm::FIELD_IN).copied().unwrap_or(0), if cs != 0 { ctx.vm.heap.get_string(cs).map(|s| s.to_string()).unwrap_or_default() } else { String::new() }, fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0))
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
                Some(DalvikObject::Instance { fields, .. }) => (fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize, fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize),
                _ => (0, 0),
            };

            if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(own_buf) {
                let total = count.min(b.len());
                if pos < total {
                    raw = b[pos..total].iter().map(|&x| x as u8).collect();
                }
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_POS.to_string(), count as u32);
            }
        } else if in_id != 0 {
            loop {
                match read_stream_byte(ctx.vm, in_id)? {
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

    Ok((units_id, dpos, units_len))
}

fn dis_read_bytes(ctx: &mut NativeCall, n: usize) -> Result<Vec<u8>, String> {
    let this_id = ctx.this();
    let mut out = Vec::with_capacity(n);

    for _ in 0..n {
        match read_stream_byte(ctx.vm, this_id)? {
            Some(b) if b >= 0 => out.push(b as u8),
            _ => return Err("java.io.EOFException".to_string()),
        }
    }

    Ok(out)
}

fn resolve_buf_stream(vm: &Vm, id: u32) -> Result<Option<(u32, u32, usize, usize)>, String> {
    if clean_class_name(vm, id) == "java/io/SequenceInputStream" || zip_stream_remaining(vm, id).is_some() {
        return Ok(None);
    }

    let mut cur = id;
    for _ in 0..64 {
        let clean = check_node_open(vm, cur)?;
        if is_unsupported_stream_class(clean) {
            return Err(unsupported_stream_error(clean));
        }

        let (buf_id, pos, count, has_buf, next) = match vm.heap.get(cur) {
            Some(DalvikObject::Instance { fields, .. }) => {
                if fields.contains_key(crate::vm::FIELD_SOCKET_HANDLE) {
                    return Ok(None);
                }

                if let Some(&pb_id) = fields.get("pb_buf") {
                    let pb_pos = fields.get("pb_pos").copied().unwrap_or(0) as usize;
                    if matches!(vm.heap.get(pb_id), Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) if pb_pos < bytes.len()) {
                        return Ok(None);
                    }
                }

                (fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0), fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize, fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize, fields.contains_key(crate::vm::FIELD_BUF), fields.get(crate::vm::FIELD_IN).copied().unwrap_or(0))
            }
            _ => return Err(unsupported_stream_error(clean)),
        };

        if has_buf {
            if buf_id == 0 || !matches!(vm.heap.get(buf_id), Some(DalvikObject::Array { data: ArrayData::Byte(_), .. })) {
                return Err(unsupported_stream_error(clean));
            }

            return Ok(Some((cur, buf_id, pos, count)));
        }

        if next == 0 {
            if matches!(clean, "java/io/FilterInputStream" | "java/io/BufferedInputStream" | "java/io/DataInputStream" | "java/io/PushbackInputStream") {
                return Err("java.lang.NullPointerException".to_string());
            }

            return Err(unsupported_stream_error(clean));
        }

        if next == cur {
            return Err(unsupported_stream_error(clean));
        }

        cur = next;
    }

    Err("java.io.IOException: unsupported stream type (wrapper cycle)".to_string())
}

fn drain_buf_stream(vm: &mut Vm, id: u32, max: usize) -> Result<Option<Vec<i8>>, String> {
    if zip_stream_remaining(vm, id).is_some() {
        let mut bytes: Vec<i8> = Vec::new();
        let mut chunk = [0u8; 8192];
        while bytes.len() < max {
            let want = (max - bytes.len()).min(chunk.len());
            let n = read_zip_stream_chunk(vm, id, &mut chunk[..want]).unwrap()?;
            if n == 0 {
                break;
            }
            // SAFETY: i8 and u8 have identical size and layout.
            bytes.extend_from_slice(unsafe { &*(&chunk[..n] as *const [u8] as *const [i8]) });
        }
        return Ok(Some(bytes));
    }

    let Some((cur, buf_id, pos, count)) = resolve_buf_stream(vm, id)? else {
        return Ok(None);
    };

    let bytes = match vm.heap.get(buf_id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => {
            let total = count.min(bytes.len());
            let start = pos.min(total);
            let take = max.min(total - start);
            bytes[start..start + take].to_vec()
        }
        _ => Vec::new(),
    };

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cur) {
        set_field_u32(fields, crate::vm::FIELD_POS, (pos + bytes.len()) as u32);
    }

    Ok(Some(bytes))
}

fn bulk_read_stream(ctx: &mut NativeCall, this_id: u32) -> Result<Option<u64>, String> {
    if ctx.args.len() == 1 {
        return match read_stream_byte(ctx.vm, this_id)? {
            Some(b) if b >= 0 => Ok(Some(b as u64)),
            _ => Ok(Some(0xffffffff)),
        };
    }

    let dst_id = ctx.arg(1);
    let total = match ctx.vm.heap.get(dst_id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
        _ => return Err("java.lang.NullPointerException".to_string()),
    };

    let (off, len) = if ctx.args.len() >= 4 { check_stream_range(ctx.arg(2), ctx.arg(3), total)? } else { (0, total) };
    if len == 0 {
        return Ok(Some(0));
    }

    if let Some(stream) = zip_stream_in_chain(ctx.vm, this_id) {
        let n = match ctx.vm.heap.get_mut(dst_id) {
            Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) => {
                // SAFETY: i8 and u8 have identical size and layout;
                // the slice length is the checked guest range.
                let out = unsafe { &mut *(&mut dst[off..off + len] as *mut [i8] as *mut [u8]) };
                match stream {
                    ZipStreamRef::Entry(reader) => reader.lock().unwrap().read(out),
                    ZipStreamRef::Input(state) => match state.lock().unwrap().current.as_mut() {
                        Some(reader) => reader.read(out),
                        None => Ok(0),
                    },
                }
            }
            _ => return Err("java.lang.NullPointerException".to_string()),
        }
        .map_err(|e| format!("java.util.zip.ZipException: {}", e))?;
        if n == 0 {
            return Ok(Some(0xffffffff));
        }
        return Ok(Some(n as u64));
    }

    if let Some((cur, buf_id, pos, count)) = resolve_buf_stream(ctx.vm, this_id)?
        && dst_id != buf_id {
        let buf_len = match ctx.vm.heap.get(buf_id) {
            Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => bytes.len(),
            _ => 0,
        };
        let take = len.min(count.min(buf_len).saturating_sub(pos));
        if take == 0 {
            return Ok(Some(0xffffffff));
        }

        ctx.vm.heap.copy_byte_range(buf_id, pos, dst_id, off, take);
        if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(cur) {
            set_field_u32(fields, crate::vm::FIELD_POS, (pos + take) as u32);
        }

        return Ok(Some(take as u64));
    }

    let mut n = 0usize;
    while n < len {
        match read_stream_byte(ctx.vm, this_id)? {
            Some(b) if b >= 0 => {
                if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                    dst[off + n] = b as i8;
                }

                n += 1;
            }
            _ => break,
        }
    }

    if n == 0 {
        return Ok(Some(0xffffffff));
    }

    Ok(Some(n as u64))
}

// Console state is the host terminal state, nothing invented: a
// console exists only when standard input and standard output are
// both terminals, matching the JDK istty check behind
// System.console(). The console charset is this VM's fixed UTF-8
// (file.encoding, and what PrintStream writes), on every host.
pub(crate) fn console_is_terminal() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

pub(crate) fn console_charset_name(vm: &Vm) -> String {
    vm.properties.get("file.encoding").cloned().unwrap_or_else(|| "UTF-8".to_string())
}

fn console_write_text(vm: &mut Vm, text: &str) {
    if let Some(buf) = &mut vm.stdout_buffer {
        buf.push_str(text);
    } else {
        use std::io::Write;
        print!("{}", text);
        let _ = std::io::stdout().flush();
    }
}

// One line from host standard input, byte at a time so no buffered
// reader swallows bytes a later System.in read should see. Returns
// None at end of stream before any byte, like the JDK. The line
// terminator (LF, CRLF, or CR) is not part of the result; the byte
// after a lone CR is kept in the console pushback field.
fn console_read_line(vm: &mut Vm, this_id: u32) -> Result<Option<String>, String> {
    use std::io::Read;
    let mut bytes: Vec<u8> = Vec::new();
    loop {
        let pending = match vm.heap.get(this_id) {
            Some(DalvikObject::Instance { fields, .. }) => fields.get("pushback").copied().unwrap_or(0),
            _ => 0,
        };
        let byte = if pending != 0 {
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("pushback".to_string(), 0);
            }
            (pending - 1) as u8
        } else {
            let mut buf = [0u8; 1];
            match std::io::stdin().read(&mut buf) {
                Ok(0) => {
                    if bytes.is_empty() {
                        return Ok(None);
                    }
                    break;
                }
                Ok(_) => buf[0],
                Err(e) => return Err(format!("java.io.IOException: {}", e)),
            }
        };
        if byte == b'\n' {
            break;
        }
        if byte == b'\r' {
            let mut buf = [0u8; 1];
            if let Ok(1) = std::io::stdin().read(&mut buf)
                && buf[0] != b'\n'
                && let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("pushback".to_string(), buf[0] as u32 + 1);
            }
            break;
        }
        bytes.push(byte);
    }
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

fn console_prompt(ctx: &mut NativeCall) -> Result<(), String> {
    // readLine/readPassword prompt overloads: format, write, flush.
    if ctx.args.len() > 2 {
        let text = crate::native::lang::string::format_varargs(ctx.vm, ctx.arg(1), ctx.arg(2))?;
        console_write_text(ctx.vm, &text);
    }
    Ok(())
}

pub fn invoke(ctx: &mut NativeCall, sub: u8) -> Option<Result<Option<u64>, String>> {
    if sub == 1
        && let Some(res) = file::invoke(ctx) {
        return Some(res);
    }

    match (ctx.class, ctx.method) {
        // Private static native in the JDK, probed reflectively by
        // password prompts. OpenJDK on Unix returns null
        // (console encoding is the default charset) and on Windows a
        // code page name. This VM's console is UTF-8 on every host,
        // so the charset name is the honest answer here; a caller
        // maps it to the same UTF-8 it would take from the default.
        ("java/io/Console", "encoding") => {
            let name = console_charset_name(ctx.vm);
            let id = ctx.vm.heap.alloc_string(&name);
            Some(Ok(Some(id as u64)))
        }

        ("java/io/Console", "charset") => {
            let utf8 = ctx.vm.get_static_field("Ljava/nio/charset/StandardCharsets;", "UTF_8");
            if utf8 != 0 && console_charset_name(ctx.vm).eq_ignore_ascii_case("UTF-8") {
                return Some(Ok(Some(utf8)));
            }
            let name = console_charset_name(ctx.vm);
            let name_id = ctx.vm.heap.alloc_string(&name);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/charset/Charset;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/io/Console", "isTerminal") => Some(ctx.ok_bool(console_is_terminal())),

        ("java/io/Console", "writer") => {
            let this_id = ctx.this();
            let existing = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("pw").copied().unwrap_or(0),
                _ => 0,
            };
            if existing != 0 {
                return Some(Ok(Some(existing as u64)));
            }
            let out_id = ctx.vm.get_static_field("Ljava/lang/System;", crate::vm::FIELD_OUT) as u32;
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_OUT.to_string(), out_id);
            let writer_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/PrintWriter;"),
                fields: fields.into(),
            });
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("pw".to_string(), writer_id);
            }
            Some(Ok(Some(writer_id as u64)))
        }

        ("java/io/Console", "reader") => {
            let this_id = ctx.this();
            let existing = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("reader").copied().unwrap_or(0),
                _ => 0,
            };
            if existing != 0 {
                return Some(Ok(Some(existing as u64)));
            }
            let in_id = ctx.vm.get_static_field("Ljava/lang/System;", crate::vm::FIELD_IN) as u32;
            let charset_id = ctx.vm.heap.alloc_string("UTF8");
            let units_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("C"),
                data: ArrayData::Char(Vec::new()),
            });
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_IN.to_string(), in_id);
            fields.insert(crate::vm::FIELD_CHARSET.to_string(), charset_id);
            fields.insert("units".to_string(), units_id);
            fields.insert("dpos".to_string(), 0);
            fields.insert("eof".to_string(), 0);
            let reader_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/InputStreamReader;"),
                fields: fields.into(),
            });
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("reader".to_string(), reader_id);
            }
            Some(Ok(Some(reader_id as u64)))
        }

        ("java/io/Console", "format") | ("java/io/Console", "printf") => {
            let this_id = ctx.this();
            match crate::native::lang::string::format_varargs(ctx.vm, ctx.arg(1), ctx.arg(2)) {
                Ok(text) => {
                    console_write_text(ctx.vm, &text);
                    Some(Ok(Some(this_id as u64)))
                }
                Err(e) => Some(Err(e)),
            }
        }

        ("java/io/Console", "readLine") => {
            let this_id = ctx.this();
            if let Err(e) = console_prompt(ctx) {
                return Some(Err(e));
            }
            match console_read_line(ctx.vm, this_id) {
                Ok(Some(line)) => {
                    let id = ctx.vm.heap.alloc_string_owned(line);
                    Some(Ok(Some(id as u64)))
                }
                Ok(None) => Some(Ok(Some(0))),
                Err(e) => Some(Err(e)),
            }
        }

        // Echo is not disabled: this VM has no termios control, so a
        // password typed at a terminal stays visible, the same as the
        // System.in fallback callers use without a console. The
        // limit is stated in COMPATIBILITY.md, not hidden.
        ("java/io/Console", "readPassword") => {
            let this_id = ctx.this();
            if let Err(e) = console_prompt(ctx) {
                return Some(Err(e));
            }
            match console_read_line(ctx.vm, this_id) {
                Ok(Some(line)) => {
                    let units: Vec<u16> = line.encode_utf16().collect();
                    let id = ctx.vm.heap.alloc(DalvikObject::Array {
                        element_type: crate::vm::intern_class_name("C"),
                        data: ArrayData::Char(units),
                    });
                    Some(Ok(Some(id as u64)))
                }
                Ok(None) => Some(Ok(Some(0))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/io/Console", "flush") => {
            use std::io::Write;
            let _ = std::io::stdout().flush();
            Some(Ok(None))
        }

        ("java/io/PrintStream", "println") | ("java/io/PrintWriter", "println") => {
            let this_id = ctx.this();
            let is_err = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get(crate::vm::FIELD_IS_ERR).copied().unwrap_or(0) == 1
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
                } else if let Ok(s_id) = crate::interp::invoke_instance_method(ctx.vm, obj_id, crate::vm::METHOD_TO_STRING, &[]) {
                    ctx.vm.heap.get_string(s_id as u32).unwrap_or("").to_string()
                } else {
                    format_arg(ctx.vm, ctx.shorty, ctx.rest_args(1))
                }
            } else {
                format_arg(ctx.vm, ctx.shorty, ctx.rest_args(1))
            };

            let has_target = matches!(ctx.vm.heap.get(this_id), Some(DalvikObject::Instance { fields, .. }) if fields.contains_key(crate::vm::FIELD_OUT) || fields.contains_key(crate::vm::FIELD_PATH));
            if has_target || ctx.class == "java/io/PrintWriter" {
                if deliver_text(ctx.vm, this_id, &format!("{text}\n")).is_err() {
                    set_trouble(ctx, this_id);
                }

                return Some(Ok(None));
            }

            if stream_closed(ctx.vm, this_id) {
                set_trouble(ctx, this_id);
                return Some(Ok(None));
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
                fields.get(crate::vm::FIELD_IS_ERR).copied().unwrap_or(0) == 1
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
                } else if let Ok(s_id) = crate::interp::invoke_instance_method(ctx.vm, obj_id, crate::vm::METHOD_TO_STRING, &[]) {
                    ctx.vm.heap.get_string(s_id as u32).unwrap_or("").to_string()
                } else {
                    format_arg(ctx.vm, ctx.shorty, ctx.rest_args(1))
                }
            } else {
                format_arg(ctx.vm, ctx.shorty, ctx.rest_args(1))
            };

            let has_target = matches!(ctx.vm.heap.get(this_id), Some(DalvikObject::Instance { fields, .. }) if fields.contains_key(crate::vm::FIELD_OUT) || fields.contains_key(crate::vm::FIELD_PATH));
            if has_target || ctx.class == "java/io/PrintWriter" {
                if deliver_text(ctx.vm, this_id, &text).is_err() {
                    set_trouble(ctx, this_id);
                }

                return Some(Ok(None));
            }

            if stream_closed(ctx.vm, this_id) {
                set_trouble(ctx, this_id);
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

        ("java/io/InputStream", "<init>") | ("java/io/ByteArrayInputStream", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() > 1 {
                let buf_id = ctx.arg(1);
                let total = if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(buf_id) {
                    b.len() as u32
                } else {
                    return Some(Err("java.lang.NullPointerException".to_string()));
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
                    fields.insert(crate::vm::FIELD_BUF.to_string(), buf_id);
                    fields.insert(crate::vm::FIELD_POS.to_string(), pos);
                    fields.insert(crate::vm::FIELD_COUNT.to_string(), count);
                    fields.insert("mark".to_string(), pos);
                }
            }

            Some(Ok(None))
        }

        (c, "mark") if c.ends_with("InputStream") => {
            let this_id = ctx.this();
            let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(stream_id) {
                let pos = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0);
                fields.insert("mark".to_string(), pos);
            }

            Some(Ok(None))
        }

        (c, "markSupported") if c.ends_with("InputStream") => {
            if c == "java/io/PushbackInputStream" || c == "java/io/SequenceInputStream" {
                return Some(Ok(Some(0)));
            }

            let this_id = ctx.this();
            let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);
            let supported = matches!(ctx.vm.heap.get(stream_id), Some(DalvikObject::Instance { fields, .. }) if fields.contains_key(crate::vm::FIELD_BUF));

            Some(Ok(Some(if supported { 1 } else { 0 })))
        }

        (c, "reset") if c.ends_with("InputStream") => {
            if c == "java/io/PushbackInputStream" || c == "java/io/SequenceInputStream" {
                return Some(Err("java.io.IOException: mark/reset not supported".to_string()));
            }

            let this_id = ctx.this();
            let (stream_id, _) = resolve_wrapped_stream(ctx.vm, this_id);
            let is_buf = matches!(ctx.vm.heap.get(stream_id), Some(DalvikObject::Instance { fields, .. }) if fields.contains_key(crate::vm::FIELD_BUF));

            if !is_buf {
                return Some(Err("java.io.IOException: mark/reset not supported".to_string()));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(stream_id) {
                let mark = fields.get("mark").copied().unwrap_or(0);
                fields.insert(crate::vm::FIELD_POS.to_string(), mark);
            }

            Some(Ok(None))
        }

        ("java/io/PushbackInputStream", "<init>") => {
            let this_id = ctx.this();
            let in_id = ctx.arg(1);
            let capacity = if ctx.args.len() > 2 { ctx.arg(2) as i32 } else { 1 };
            if capacity <= 0 {
                return Some(Err("java.lang.IllegalArgumentException: size <= 0".to_string()));
            }

            let pb_id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("B"), data: ArrayData::Byte(Vec::new()) });

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_IN.to_string(), in_id);
                fields.insert("pb_buf".to_string(), pb_id);
                fields.insert("pb_pos".to_string(), 0);
                fields.insert("pb_capacity".to_string(), capacity as u32);
            }

            Some(Ok(None))
        }

        ("java/io/PushbackInputStream", "unread") => {
            let this_id = ctx.this();
            if let Err(e) = check_node_open(ctx.vm, this_id) {
                return Some(Err(e));
            }

            let bytes: Vec<i8> = match parse_byte_arg(ctx) {
                Ok(b) => b.iter().map(|&x| x as i8).collect(),
                Err(e) => return Some(Err(e)),
            };

            let (mut pb_id, capacity, remaining) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let pb_id = fields.get("pb_buf").copied().unwrap_or(0);
                    let pb_len = match ctx.vm.heap.get(pb_id) {
                        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                        _ => 0,
                    };

                    let capacity = fields.get("pb_capacity").copied().map(|c| c as usize).unwrap_or_else(|| if pb_len > 0 { pb_len } else { 1 });
                    (pb_id, capacity, pb_remaining(ctx.vm, fields))
                }
                _ => (0, 1, 0),
            };

            if !pushback_capacity_ok(remaining, bytes.len(), capacity) {
                return Some(Err("java.io.IOException: Pushback buffer is full".to_string()));
            }

            if pb_id == 0 {
                pb_id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("B"), data: ArrayData::Byte(Vec::new()) });
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("pb_buf".to_string(), pb_id);
                    fields.insert("pb_pos".to_string(), 0);
                    fields.insert("pb_capacity".to_string(), capacity as u32);
                }
            }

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
            if let Err(e) = check_node_open(ctx.vm, this_id) {
                return Some(Err(e));
            }

            Some(bulk_read_stream(ctx, this_id))
        }

        ("java/io/SequenceInputStream", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() == 2 || ctx.sig.map(|s| s.contains("Enumeration")).unwrap_or(false) || clean_class_name(ctx.vm, ctx.arg(1)).ends_with("Enumeration") {
                return Some(Err("java.lang.UnsupportedOperationException: SequenceInputStream(Enumeration) not supported".to_string()));
            }

            let first = ctx.arg(1);
            let second = ctx.arg(2);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_IN.to_string(), first);
                fields.insert("in2".to_string(), second);
                fields.insert("switched".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/SequenceInputStream", "read") => {
            let this_id = ctx.this();
            Some(bulk_read_stream(ctx, this_id))
        }

        (c, "read") if c.ends_with("InputStream") => {
            let this_id = ctx.this();
            if is_unsupported_stream_class(c) || is_unsupported_stream_class(clean_class_name(ctx.vm, this_id)) {
                return Some(Err(unsupported_stream_error(c)));
            }

            if let Err(e) = check_node_open(ctx.vm, this_id) {
                return Some(Err(e));
            }

            if ctx.args.len() > 1 {
                let dst_id = ctx.arg(1);
                let dst_total = match ctx.vm.heap.get(dst_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };

                let len = if ctx.args.len() >= 4 {
                    match check_stream_range(ctx.arg(2), ctx.arg(3), dst_total) {
                        Ok((_, len)) => len,
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    dst_total
                };

                if len == 0 {
                    return Some(Ok(Some(0)));
                }
            }

            if ctx.args.len() > 1 && dex_override(ctx.vm, this_id, "read", "()I") {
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
                    (0, dst_total)
                };
                if len == 0 {
                    return Some(Ok(Some(0)));
                }
                let mut count = 0usize;
                while count < len {
                    match input_override_read_byte(ctx.vm, this_id) {
                        Ok(b) if b >= 0 => {
                            if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                                dst[off + count] = b as i8;
                            }
                            count += 1;
                        }
                        Ok(_) => break,
                        Err(e) => return Some(Err(e)),
                    }
                }
                if count == 0 {
                    return Some(Ok(Some(0xffffffff)));
                }
                return Some(Ok(Some(count as u64)));
            }

            let mut slow = false;
            let mut cur = this_id;
            for _ in 0..64 {
                let node_clean = clean_class_name(ctx.vm, cur);
                if node_clean == "java/io/SequenceInputStream" || node_clean == "java/io/PushbackInputStream" {
                    slow = true;
                    break;
                }

                let (pb, has_buf, has_socket, next) = match ctx.vm.heap.get(cur) {
                    Some(DalvikObject::Instance { fields, .. }) => (pb_remaining(ctx.vm, fields), fields.contains_key(crate::vm::FIELD_BUF), fields.contains_key(crate::vm::FIELD_SOCKET_HANDLE), fields.get(crate::vm::FIELD_IN).copied().unwrap_or(0)),
                    _ => (0, false, false, 0),
                };

                if pb > 0 {
                    slow = true;
                    break;
                }

                if has_buf || has_socket || next == 0 || next == cur {
                    break;
                }

                cur = next;
            }

            if slow {
                return Some(bulk_read_stream(ctx, this_id));
            }

            let (stream_id, socket_handle) = resolve_wrapped_stream(ctx.vm, this_id);
            if let Err(e) = check_node_open(ctx.vm, stream_id) {
                return Some(Err(e));
            }

            if let Some(handle) = socket_handle {
                let args = ctx.args.to_vec();
                return Some(crate::native::net::read_socket_stream(ctx.vm, handle, &args));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
                let buf_id = fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0);
                let pos = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize;
                let count = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize;

                if ctx.args.len() == 1 {
                    if let Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) = ctx.vm.heap.get(buf_id) {
                        let total = count.min(bytes.len());
                        if pos < total {
                            let b = (bytes[pos] as u8) as u64;
                            if let Some(DalvikObject::Instance { fields: f2, .. }) = ctx.vm.heap.get_mut(stream_id) {
                                set_field_u32(f2, crate::vm::FIELD_POS, (pos + 1) as u32);
                            }

                            return Some(Ok(Some(b)));
                        }

                        return Some(Ok(Some(0xffffffff)));
                    }

                    return Some(bulk_read_stream(ctx, this_id));
                }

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
                    (0, dst_total)
                };

                let src_len = match ctx.vm.heap.get(buf_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => bytes.len(),
                    _ => return Some(bulk_read_stream(ctx, this_id)),
                };

                let total = count.min(src_len);
                if pos >= total {
                    return Some(Ok(Some(0xffffffff)));
                }

                let actual = len.min(total - pos);
                ctx.vm.heap.copy_byte_range(buf_id, pos, dst_id, off, actual);

                if let Some(DalvikObject::Instance { fields: f2, .. }) = ctx.vm.heap.get_mut(stream_id) {
                    set_field_u32(f2, crate::vm::FIELD_POS, (pos + actual) as u32);
                }

                return Some(Ok(Some(actual as u64)));
            }

            Some(bulk_read_stream(ctx, this_id))
        }

        (c, "readAllBytes") if c.ends_with("InputStream") => {
            let this_id = ctx.this();
            if dex_override(ctx.vm, this_id, "read", "()I") {
                // JDK readAllBytes reads in chunks through
                // read(byte[], int, int), whose default loops the
                // single-byte read; a partial chunk is followed by
                // one more read that observes EOF.
                let mut bytes: Vec<i8> = Vec::new();
                loop {
                    let mut chunk_count = 0usize;
                    let mut hit_eof = false;
                    while chunk_count < 8192 {
                        match input_override_read_byte(ctx.vm, this_id) {
                            Ok(b) if b >= 0 => {
                                bytes.push(b as i8);
                                chunk_count += 1;
                            }
                            Ok(_) => {
                                hit_eof = true;
                                break;
                            }
                            Err(e) => return Some(Err(e)),
                        }
                    }
                    if hit_eof {
                        if chunk_count > 0 {
                            match input_override_read_byte(ctx.vm, this_id) {
                                Ok(b) if b >= 0 => bytes.push(b as i8),
                                Ok(_) => {}
                                Err(e) => return Some(Err(e)),
                            }
                        }
                        break;
                    }
                }
                let id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("B"), data: ArrayData::Byte(bytes) });
                return Some(Ok(Some(id as u64)));
            }
            if is_unsupported_stream_class(c) || is_unsupported_stream_class(clean_class_name(ctx.vm, this_id)) {
                return Some(Err(unsupported_stream_error(c)));
            }

            if let Some(stream) = zip_stream_in_chain(ctx.vm, this_id) {
                // Reserve from the declared remaining, capped so a
                // hostile declared size cannot force a huge
                // allocation before any byte is actually read;
                // growth past the cap is by actual chunks.
                let remaining = match &stream {
                    ZipStreamRef::Entry(reader) => reader.lock().unwrap().remaining(),
                    ZipStreamRef::Input(state) => state.lock().unwrap().current.as_ref().map(|reader| reader.remaining()).unwrap_or(0),
                };
                let mut bytes: Vec<i8> = Vec::with_capacity(remaining.min(1024 * 1024) as usize);
                let mut chunk = [0u8; 8192];
                loop {
                    let n = match &stream {
                        ZipStreamRef::Entry(reader) => reader.lock().unwrap().read(&mut chunk),
                        ZipStreamRef::Input(state) => match state.lock().unwrap().current.as_mut() {
                            Some(reader) => reader.read(&mut chunk),
                            None => Ok(0),
                        },
                    };
                    let n = match n {
                        Ok(n) => n,
                        Err(e) => return Some(Err(format!("java.util.zip.ZipException: {}", e))),
                    };
                    if n == 0 {
                        break;
                    }
                    // SAFETY: i8 and u8 have identical size and layout.
                    bytes.extend_from_slice(unsafe { &*(&chunk[..n] as *const [u8] as *const [i8]) });
                }
                let id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("B"), data: ArrayData::Byte(bytes) });
                return Some(Ok(Some(id as u64)));
            }

            let bytes: Vec<i8> = match drain_buf_stream(ctx.vm, this_id, usize::MAX) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => {
                    let mut bytes: Vec<i8> = Vec::new();
                    loop {
                        match read_stream_byte(ctx.vm, this_id) {
                            Ok(Some(b)) if b >= 0 => bytes.push(b as i8),
                            Ok(_) => break,
                            Err(e) => return Some(Err(e)),
                        }
                    }

                    bytes
                }
                Err(e) => return Some(Err(e)),
            };

            let id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("B"), data: ArrayData::Byte(bytes) });
            Some(Ok(Some(id as u64)))
        }

        (c, "readNBytes") if c.ends_with("InputStream") => {
            let this_id = ctx.this();
            if is_unsupported_stream_class(c) || is_unsupported_stream_class(clean_class_name(ctx.vm, this_id)) {
                return Some(Err(unsupported_stream_error(c)));
            }

            if ctx.sig_has_param("[B") || (ctx.sig.is_none() && ctx.args.len() >= 4) {
                let dst_id = ctx.arg(1);
                let dst_total = match ctx.vm.heap.get(dst_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };

                let (off, len) = match check_stream_range(ctx.arg(2), ctx.arg(3), dst_total) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                };

                if let Ok(Some((cur, buf_id, pos, total_count))) = resolve_buf_stream(ctx.vm, this_id)
                    && dst_id != buf_id {
                    let buf_len = match ctx.vm.heap.get(buf_id) {
                        Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => bytes.len(),
                        _ => 0,
                    };
                    let take = len.min(total_count.min(buf_len).saturating_sub(pos));
                    ctx.vm.heap.copy_byte_range(buf_id, pos, dst_id, off, take);
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(cur) {
                        set_field_u32(fields, crate::vm::FIELD_POS, (pos + take) as u32);
                    }

                    return Some(Ok(Some(take as u64)));
                }

                let mut count = 0usize;
                while count < len {
                    match read_stream_byte(ctx.vm, this_id) {
                        Ok(Some(b)) if b >= 0 => {
                            if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                                dst[off + count] = b as i8;
                            }

                            count += 1;
                        }
                        Ok(_) => break,
                        Err(e) => return Some(Err(e)),
                    }
                }

                return Some(Ok(Some(count as u64)));
            }

            let len = ctx.arg_i32(1);
            if len < 0 {
                return Some(Err("java.lang.IllegalArgumentException: len < 0".to_string()));
            }

            let bytes: Vec<i8> = match drain_buf_stream(ctx.vm, this_id, len as usize) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => {
                    let mut bytes: Vec<i8> = Vec::new();
                    while bytes.len() < len as usize {
                        match read_stream_byte(ctx.vm, this_id) {
                            Ok(Some(b)) if b >= 0 => bytes.push(b as i8),
                            Ok(_) => break,
                            Err(e) => return Some(Err(e)),
                        }
                    }

                    bytes
                }
                Err(e) => return Some(Err(e)),
            };

            let id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("B"), data: ArrayData::Byte(bytes) });
            Some(Ok(Some(id as u64)))
        }

        (c, "available") if c.ends_with("InputStream") => {
            let this_id = ctx.this();
            Some(available_stream(ctx.vm, this_id).map(Some))
        }

        (c, "skip") if c.ends_with("InputStream") => {
            let this_id = ctx.this();
            let n = if ctx.args.len() > 2 { ctx.arg_u64(1) as i64 } else { ctx.arg(1) as i32 as i64 };
            Some(skip_stream(ctx.vm, this_id, n).map(Some))
        }

        (c, crate::vm::METHOD_CLOSE)
            if c.ends_with("InputStream")
                || c.ends_with("OutputStream")
                || c.ends_with("Reader")
                || c.ends_with("Writer") =>
        {
            let this_id = ctx.this();
            let mut stack = vec![this_id];
            let mut visited: Vec<u32> = Vec::new();
            while let Some(cur) = stack.pop() {
                if cur == 0 || visited.contains(&cur) || visited.len() >= 64 {
                    continue;
                }

                visited.push(cur);
                let (handle, nexts) = match ctx.vm.heap.get(cur) {
                    Some(DalvikObject::Instance { fields, .. }) => (fields.get(crate::vm::FIELD_SOCKET_HANDLE).copied(), [fields.get(crate::vm::FIELD_IN).copied(), fields.get("in2").copied(), fields.get(crate::vm::FIELD_OUT).copied()]),
                    _ => (None, [None, None, None]),
                };

                if let Some(handle) = handle {
                    crate::native::net::close_socket_handle(handle);
                }

                close_zip_stream(ctx.vm, cur);
                ctx.vm.open_files.remove(&cur);
                let node_clean = clean_class_name(ctx.vm, cur);
                if node_clean != "java/io/ByteArrayInputStream" && node_clean != "java/io/ByteArrayOutputStream" && node_clean != "java/io/StringWriter"
                    && let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(cur) {
                    fields.insert(crate::vm::FIELD_CLOSED.to_string(), 1);
                }

                for next in nexts.into_iter().flatten() {
                    if next != 0 && next != cur {
                        stack.push(next);
                    }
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
            if c.ends_with("BufferedInputStream") && ctx.args.len() > 2 && (ctx.arg(2) as i32) <= 0 {
                return Some(Err("java.lang.IllegalArgumentException: size <= 0".to_string()));
            }

            if ctx.args.len() > 1 {
                let in_id = ctx.arg(1);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert(crate::vm::FIELD_IN.to_string(), in_id);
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
            if c.ends_with("BufferedOutputStream") && ctx.args.len() > 2 && (ctx.arg(2) as i32) <= 0 {
                return Some(Err("java.lang.IllegalArgumentException: size <= 0".to_string()));
            }

            if ctx.args.len() > 1 {
                let out_id = ctx.arg(1);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert(crate::vm::FIELD_OUT.to_string(), out_id);
                }
            }

            Some(Ok(None))
        }

        ("java/io/DataOutputStream", "write") => {
            let arg = match parse_byte_arg_source(ctx) {
                Ok(arg) => arg,
                Err(e) => return Some(Err(e)),
            };

            Some(dos_write_byte_arg(ctx, arg).map(|_| None))
        }

        ("java/io/DataOutputStream", "writeInt") => Some(dos_write(ctx, &(ctx.arg(1) as i32).to_be_bytes()).map(|_| None)),
        ("java/io/DataOutputStream", "writeLong") => Some(dos_write(ctx, &(ctx.arg_u64(1) as i64).to_be_bytes()).map(|_| None)),
        ("java/io/DataOutputStream", "writeDouble") => Some(dos_write(ctx, &f64::from_bits(ctx.arg_u64(1)).to_be_bytes()).map(|_| None)),
        ("java/io/DataOutputStream", "writeFloat") => Some(dos_write(ctx, &f32::from_bits(ctx.arg(1)).to_be_bytes()).map(|_| None)),
        ("java/io/DataOutputStream", "writeBoolean") => Some(dos_write(ctx, &[if ctx.arg(1) != 0 { 1 } else { 0 }]).map(|_| None)),
        ("java/io/DataOutputStream", "writeByte") => Some(dos_write(ctx, &[ctx.arg(1) as u8]).map(|_| None)),
        ("java/io/DataOutputStream", "writeShort") => Some(dos_write(ctx, &(ctx.arg(1) as i16).to_be_bytes()).map(|_| None)),
        ("java/io/DataOutputStream", "writeChar") => Some(dos_write(ctx, &(ctx.arg(1) as u16).to_be_bytes()).map(|_| None)),

        ("java/io/DataOutputStream", "writeBytes") => {
            let text = match ctx.vm.heap.get_string(ctx.arg(1)) {
                Some(s) => s.to_string(),
                None => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let bytes: Vec<u8> = text.encode_utf16().map(|unit| unit as u8).collect();
            Some(dos_write(ctx, &bytes).map(|_| None))
        }

        ("java/io/DataOutputStream", "writeChars") => {
            let text = match ctx.vm.heap.get_string(ctx.arg(1)) {
                Some(s) => s.to_string(),
                None => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let mut bytes = Vec::with_capacity(text.len() * 2);
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&unit.to_be_bytes());
            }

            Some(dos_write(ctx, &bytes).map(|_| None))
        }

        ("java/io/DataOutputStream", "writeUTF") => {
            let text = match ctx.vm.heap.get_string(ctx.arg(1)) {
                Some(s) => s.to_string(),
                None => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let bytes = match write_utf_bytes(&text) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };

            Some(dos_write(ctx, &bytes).map(|_| None))
        }

        ("java/io/DataOutputStream", "size") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "size") as u64)))
        }

        ("java/io/PrintStream", "write") => {
            let this_id = ctx.this();
            let arg = match parse_byte_arg_source(ctx) {
                Ok(arg) => arg,
                Err(e) => return Some(Err(e)),
            };

            if write_stream_byte_arg(ctx.vm, this_id, arg).is_err() {
                set_trouble(ctx, this_id);
            }

            Some(Ok(None))
        }

        (c, "write") if c.ends_with("OutputStream") => {
            let this_id = ctx.this();
            let arg = match parse_byte_arg_source(ctx) {
                Ok(arg) => arg,
                Err(e) => return Some(Err(e)),
            };

            if ctx.sig != Some("(I)V") && dex_override(ctx.vm, this_id, "write", "(I)V") {
                let bytes: Vec<u8> = match arg {
                    ByteArg::One(b) => vec![b],
                    ByteArg::Array { id, off, len } => match ctx.vm.heap.get(id) {
                        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                            b[off..off + len].iter().map(|&x| x as u8).collect()
                        }
                        _ => Vec::new(),
                    },
                };
                for byte in bytes {
                    if let Err(e) = crate::interp::invoke_instance_method_sig(ctx.vm, this_id, "write", &[byte as u32], Some("(I)V")) {
                        return Some(Err(e));
                    }
                }
                return Some(Ok(None));
            }

            if c == "java/io/ByteArrayOutputStream" {
                let has_buf = matches!(ctx.vm.heap.get(this_id), Some(DalvikObject::Instance { fields, .. }) if fields.contains_key(crate::vm::FIELD_BUF));
                if !has_buf {
                    let arr_id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("B"), data: ArrayData::Byte(Vec::new()) });
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert(crate::vm::FIELD_BUF.to_string(), arr_id);
                        fields.insert(crate::vm::FIELD_COUNT.to_string(), 0);
                    }
                }
            }

            Some(write_stream_byte_arg(ctx.vm, this_id, arg).map(|_| None))
        }

        (c, "flush") if c.ends_with("OutputStream") || c.ends_with("Writer") => {
            let this_id = ctx.this();
            if c == "java/io/PrintWriter" {
                if flush_stream(ctx.vm, this_id).is_err() {
                    set_trouble(ctx, this_id);
                }

                return Some(Ok(None));
            }

            Some(flush_stream(ctx.vm, this_id).map(|_| None))
        }

        ("java/io/ByteArrayOutputStream", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() > 1 && (ctx.arg(1) as i32) < 0 {
                return Some(Err("java.lang.IllegalArgumentException: Negative initial size".to_string()));
            }

            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(Vec::new()),
            });

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_BUF.to_string(), arr_id);
                fields.insert(crate::vm::FIELD_COUNT.to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/ByteArrayOutputStream", "toByteArray") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let buf_id = fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0);
                let count = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize;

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
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_COUNT) as u64)))
        }

        ("java/io/ByteArrayOutputStream", "reset") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let buf_id = fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0);
                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(b),
                    ..
                }) = ctx.vm.heap.get_mut(buf_id)
                {
                    b.clear();
                }
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_COUNT.to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/ByteArrayOutputStream", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let (buf_id, count) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0), fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize),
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
                ctx.vm.heap.get_string(ctx.arg(1)).map(canonical_encoding).unwrap_or_else(|| "UTF8".to_string())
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
                Some(DalvikObject::Instance { fields, .. }) => (fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0), fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize),
                _ => (0, 0),
            };

            let raw: Vec<u8> = match ctx.vm.heap.get(buf_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                    let total = count.min(b.len());
                    b[..total].iter().map(|&x| x as u8).collect()
                }
                _ => Vec::new(),
            };

            if out_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            Some(write_stream_bytes(ctx.vm, out_id, &raw).map(|_| None))
        }

        ("java/io/BufferedReader", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() > 2 && (ctx.arg(2) as i32) <= 0 {
                return Some(Err("java.lang.IllegalArgumentException: Buffer size <= 0".to_string()));
            }

            let in_id = ctx.arg(1);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_IN.to_string(), in_id);
                fields.insert(crate::vm::FIELD_POS.to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/BufferedReader", "readLine") => {
            let this_id = ctx.this();
            let in_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get(crate::vm::FIELD_IN).copied().unwrap_or(0)
            } else {
                0
            };

            let mut curr_in = in_id;
            while let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(curr_in) {
                if fields.contains_key("str") || fields.contains_key(crate::vm::FIELD_BUF) {
                    break;
                }

                if let Some(&next_in) = fields.get(crate::vm::FIELD_IN)
                    && next_in != 0 && next_in != curr_in {
                    curr_in = next_in;
                    continue;
                }

                break;
            }

            let text = if curr_in != 0 {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(curr_in) {
                    if let Some(&str_id) = fields.get("str") {
                        ctx.vm.heap.get_string(str_id).map(|s| s.to_string())
                    } else if let Some(&buf_id) = fields.get(crate::vm::FIELD_BUF) {
                        if let Some(DalvikObject::Array {
                            data: ArrayData::Byte(bytes),
                            ..
                        }) = ctx.vm.heap.get(buf_id)
                        {
                            let count = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(bytes.len() as u32) as usize;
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
                    fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize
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
                    fields.insert(crate::vm::FIELD_POS.to_string(), next_pos as u32);
                }

                let line_id = ctx.vm.heap.alloc_string(&line);
                return Some(Ok(Some(line_id as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/io/DataInputStream", "readFully") => {
            let this_id = ctx.this();
            let dst_id = ctx.arg(1);
            let total = match ctx.vm.heap.get(dst_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let (off, len) = if ctx.args.len() >= 4 {
                match check_stream_range(ctx.arg(2), ctx.arg(3), total) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                (0, total)
            };

            for i in 0..len {
                match read_stream_byte(ctx.vm, this_id) {
                    Ok(Some(b)) if b >= 0 => {
                        if let Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                            dst[off + i] = b as i8;
                        }
                    }
                    Ok(_) => return Some(Err("java.io.EOFException".to_string())),
                    Err(e) => return Some(Err(e)),
                }
            }

            Some(Ok(None))
        }

        ("java/io/DataInputStream", "readInt") => match dis_read_bytes(ctx, 4) {
            Ok(b) => Some(Ok(Some(i32::from_be_bytes(b.try_into().unwrap()) as u32 as u64))),
            Err(e) => Some(Err(e)),
        },

        ("java/io/DataInputStream", "readShort") => match dis_read_bytes(ctx, 2) {
            Ok(b) => Some(Ok(Some(i16::from_be_bytes(b.try_into().unwrap()) as i32 as u32 as u64))),
            Err(e) => Some(Err(e)),
        },

        ("java/io/DataInputStream", "readByte") => match dis_read_bytes(ctx, 1) {
            Ok(b) => Some(Ok(Some(b[0] as i8 as i32 as u32 as u64))),
            Err(e) => Some(Err(e)),
        },

        ("java/io/DataInputStream", "readUnsignedByte") => match dis_read_bytes(ctx, 1) {
            Ok(b) => Some(Ok(Some(b[0] as u64))),
            Err(e) => Some(Err(e)),
        },

        ("java/io/DataInputStream", "readUnsignedShort") => match dis_read_bytes(ctx, 2) {
            Ok(b) => Some(Ok(Some(u16::from_be_bytes(b.try_into().unwrap()) as u64))),
            Err(e) => Some(Err(e)),
        },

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
                ctx.vm.heap.get_string(ctx.arg(2)).map(canonical_encoding).unwrap_or_else(|| "UTF8".to_string())
            } else {
                "UTF8".to_string()
            };

            let charset_id = ctx.vm.heap.alloc_string(&charset_name);
            let units_id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("C"), data: ArrayData::Char(Vec::new()) });

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_IN.to_string(), in_id);
                fields.insert(crate::vm::FIELD_CHARSET.to_string(), charset_id);
                fields.insert("units".to_string(), units_id);
                fields.insert("dpos".to_string(), 0);
                fields.insert("eof".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/FileReader", "<init>") => {
            let this_id = ctx.this();
            if ctx.arg(1) == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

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
                        fields.insert(crate::vm::FIELD_BUF.to_string(), arr_id);
                        fields.insert(crate::vm::FIELD_POS.to_string(), 0);
                        fields.insert(crate::vm::FIELD_COUNT.to_string(), bytes.len() as u32);
                        fields.insert(crate::vm::FIELD_CHARSET.to_string(), charset_id);
                        fields.insert("units".to_string(), units_id);
                        fields.insert("dpos".to_string(), 0);
                        fields.insert("eof".to_string(), 0);
                    }

                    Some(Ok(None))
                }
                Err(e) => Some(Err(file_not_found(&path_str, &e))),
            }
        }

        ("java/io/InputStreamReader", "read") => {
            let this_id = ctx.this();
            if let Err(e) = check_node_open(ctx.vm, this_id) {
                return Some(Err(e));
            }

            // read(CharBuffer) writes into the buffer backing array at
            // its position and advances the position by the count read.
            let mut char_buffer_id = 0u32;
            let mut char_buffer_pos = 0u32;
            let (dst_id, off, len) = if ctx.args.len() == 1 {
                (0, 0, 1)
            } else if ctx.sig.is_some_and(|sig| sig.contains("CharBuffer")) {
                let buffer_id = ctx.arg(1);
                let (hb, offset, pos, lim) = match ctx.vm.heap.get(buffer_id) {
                    Some(DalvikObject::Instance { fields, .. }) => (
                        fields.get("hb").copied().or_else(|| fields.get(crate::vm::FIELD_ARRAY).copied()).unwrap_or(0),
                        fields.get(crate::vm::FIELD_OFFSET).copied().or_else(|| fields.get("offset").copied()).unwrap_or(0),
                        fields.get(crate::vm::FIELD_POSITION).copied().or_else(|| fields.get("position").copied()).unwrap_or(0),
                        fields.get(crate::vm::FIELD_LIMIT).copied().or_else(|| fields.get("limit").copied()).unwrap_or(0),
                    ),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };
                if lim <= pos {
                    return Some(Ok(Some(0)));
                }
                char_buffer_id = buffer_id;
                char_buffer_pos = pos;
                (hb, (offset + pos) as usize, (lim - pos) as usize)
            } else {
                let dst_id = ctx.arg(1);
                let total = match ctx.vm.heap.get(dst_id) {
                    Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c.len(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };

                let (off, len) = if ctx.args.len() >= 4 {
                    match check_stream_range(ctx.arg(2), ctx.arg(3), total) {
                        Ok(v) => v,
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    (0, total)
                };

                if len == 0 {
                    return Some(Ok(Some(0)));
                }

                (dst_id, off, len)
            };

            let (units_id, dpos, units_len) = match isr_fill(ctx, this_id) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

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
                dst[off..off + n].copy_from_slice(&slice[..n]);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("dpos".to_string(), (dpos + n) as u32);
            }

            if char_buffer_id != 0
                && let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(char_buffer_id) {
                fields.insert("position".to_string(), char_buffer_pos + n as u32);
                fields.insert(crate::vm::FIELD_POSITION.to_string(), char_buffer_pos + n as u32);
            }

            Some(Ok(Some(n as u64)))
        }

        ("java/io/InputStreamReader", "getEncoding") | ("java/io/OutputStreamWriter", "getEncoding") => {
            let this_id = ctx.this();
            let cs = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_CHARSET).copied().unwrap_or(0),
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
                ctx.vm.heap.get_string(ctx.arg(2)).map(canonical_encoding).unwrap_or_else(|| "UTF8".to_string())
            } else {
                "UTF8".to_string()
            };

            let charset_id = ctx.vm.heap.alloc_string(&charset_name);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_OUT.to_string(), out_id);
                fields.insert(crate::vm::FIELD_CHARSET.to_string(), charset_id);
            }

            Some(Ok(None))
        }

        ("java/io/FileWriter", "<init>") => {
            let this_id = ctx.this();
            if ctx.arg(1) == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let path_str = ctx.vm.heap.get_string(ctx.arg(1)).map(|s| s.to_string()).or_else(|| get_file_path(ctx.vm, ctx.arg(1))).unwrap_or_default();
            let append = ctx.args.len() > 2 && ctx.arg(2) != 0;
            if path_str.is_empty() {
                return Some(Err("java.io.FileNotFoundException: (No such file or directory)".to_string()));
            }

            let opened = std::fs::OpenOptions::new().write(true).create(true).append(append).truncate(!append).open(&path_str);
            if let Err(e) = opened {
                return Some(Err(file_not_found(&path_str, &e)));
            }

            let path_id = ctx.vm.heap.alloc_string(&path_str);
            let charset_id = ctx.vm.heap.alloc_string("UTF8");
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_PATH.to_string(), path_id);
                fields.insert(crate::vm::FIELD_CHARSET.to_string(), charset_id);
            }

            Some(Ok(None))
        }

        (c, "write") if c == "java/io/OutputStreamWriter" || c == "java/io/FileWriter" => {
            let this_id = ctx.this();
            if let Err(e) = check_node_open(ctx.vm, this_id) {
                return Some(Err(e));
            }

            let text = match writer_text(ctx) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };

            let (out_id, charset_name) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let cs = fields.get(crate::vm::FIELD_CHARSET).copied().unwrap_or(0);
                    (fields.get(crate::vm::FIELD_OUT).copied().unwrap_or(this_id), if cs != 0 { ctx.vm.heap.get_string(cs).map(|s| s.to_string()).unwrap_or_default() } else { "UTF8".to_string() })
                }
                _ => (this_id, "UTF8".to_string()),
            };

            let bytes = encode_text(&text, &charset_name);
            Some(write_stream_bytes(ctx.vm, out_id, &bytes).map(|_| None))
        }

        ("java/io/PrintWriter", "<init>") | ("java/io/PrintStream", "<init>") => {
            let this_id = ctx.this();
            let arg_id = ctx.arg(1);
            let path_str = ctx.vm.heap.get_string(arg_id).map(|s| s.to_string()).or_else(|| {
                if clean_class_name(ctx.vm, arg_id) == "java/io/File" {
                    get_file_path(ctx.vm, arg_id)
                } else {
                    None
                }
            });

            if let Some(path_str) = path_str {
                if let Err(e) = std::fs::File::create(&path_str) {
                    return Some(Err(file_not_found(&path_str, &e)));
                }

                let path_id = ctx.vm.heap.alloc_string(&path_str);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert(crate::vm::FIELD_PATH.to_string(), path_id);
                    fields.insert("trouble".to_string(), 0);
                }

                return Some(Ok(None));
            }

            let is_err = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(arg_id) {
                fields.get(crate::vm::FIELD_IS_ERR).copied().unwrap_or(0)
            } else {
                0
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_OUT.to_string(), arg_id);
                fields.insert(crate::vm::FIELD_IS_ERR.to_string(), is_err);
                fields.insert("trouble".to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/PrintWriter", "write") => {
            let this_id = ctx.this();
            if stream_closed(ctx.vm, this_id) {
                set_trouble(ctx, this_id);
                return Some(Ok(None));
            }

            let text = match writer_text(ctx) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };

            if deliver_text(ctx.vm, this_id, &text).is_err() {
                set_trouble(ctx, this_id);
            }

            Some(Ok(None))
        }

        ("java/io/PrintWriter", "format") | ("java/io/PrintWriter", "printf") | ("java/io/PrintStream", "format") | ("java/io/PrintStream", "printf") => {
            let this_id = ctx.this();
            let fmt = match ctx.vm.heap.get_string(ctx.arg(1)) {
                Some(s) => s.to_string(),
                None => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let has_target = matches!(ctx.vm.heap.get(this_id), Some(DalvikObject::Instance { fields, .. }) if fields.contains_key(crate::vm::FIELD_OUT) || fields.contains_key(crate::vm::FIELD_PATH));
            if has_target || ctx.class == "java/io/PrintWriter" {
                if deliver_text(ctx.vm, this_id, &fmt).is_err() {
                    set_trouble(ctx, this_id);
                }
            } else if stream_closed(ctx.vm, this_id) {
                set_trouble(ctx, this_id);
            } else if let Some(buf) = &mut ctx.vm.stdout_buffer {
                buf.push_str(&fmt);
            } else {
                print!("{}", fmt);
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/io/PrintStream", "flush") => {
            let this_id = ctx.this();
            if flush_stream(ctx.vm, this_id).is_err() {
                set_trouble(ctx, this_id);
            }

            Some(Ok(None))
        }

        ("java/io/PrintStream", crate::vm::METHOD_CLOSE) => {
            let this_id = ctx.this();
            if flush_stream(ctx.vm, this_id).is_err() {
                set_trouble(ctx, this_id);
            }

            let out_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_OUT).copied().unwrap_or(0),
                _ => 0,
            };

            if out_id != 0 && clean_class_name(ctx.vm, out_id) != "java/io/ByteArrayOutputStream"
                && let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(out_id) {
                fields.insert(crate::vm::FIELD_CLOSED.to_string(), 1);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_CLOSED.to_string(), 1);
            }

            Some(Ok(None))
        }

        ("java/io/PrintWriter", "checkError") | ("java/io/PrintStream", "checkError") => {
            let this_id = ctx.this();
            if !stream_closed(ctx.vm, this_id) && flush_stream(ctx.vm, this_id).is_err() {
                set_trouble(ctx, this_id);
            }

            let trouble = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("trouble").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_bool(trouble != 0))
        }

        ("java/io/StringWriter", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() > 1 && (ctx.arg(1) as i32) < 0 {
                return Some(Err("java.lang.IllegalArgumentException: Negative initial size".to_string()));
            }

            let s_id = ctx.vm.heap.alloc_string("");
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_BUF.to_string(), s_id);
            }

            Some(Ok(None))
        }

        ("java/io/StringWriter", "write") | ("java/io/Writer", "write") => {
            let this_id = ctx.this();
            let text = match writer_text(ctx) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };

            if ctx.sig != Some("([CII)V") && dex_override(ctx.vm, this_id, "write", "([CII)V") {
                return Some(writer_override_write(ctx.vm, this_id, &text).map(|_| None));
            }
            Some(deliver_text(ctx.vm, this_id, &text).map(|_| None))
        }

        ("java/io/Writer", "append")
        | ("java/io/StringWriter", "append")
        | ("java/io/OutputStreamWriter", "append")
        | ("java/io/FileWriter", "append")
        | ("java/io/BufferedWriter", "append")
        | ("java/io/PrintWriter", "append") => {
            let this_id = ctx.this();
            let text = match append_text(ctx) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };

            if dex_override(ctx.vm, this_id, "write", "([CII)V") {
                return match writer_override_write(ctx.vm, this_id, &text) {
                    Ok(()) => Some(Ok(Some(this_id as u64))),
                    Err(e) => Some(Err(e)),
                };
            }
            match deliver_text(ctx.vm, this_id, &text) {
                Ok(()) => Some(Ok(Some(this_id as u64))),
                Err(_) if clean_class_name(ctx.vm, this_id) == "java/io/PrintWriter" => {
                    set_trouble(ctx, this_id);
                    Some(Ok(Some(this_id as u64)))
                }
                Err(e) => Some(Err(e)),
            }
        }

        ("java/io/StringWriter", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let mut res_id = 0;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
                && let Some(&buf_id) = fields.get(crate::vm::FIELD_BUF) {
                res_id = buf_id;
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
        ("java/io/StringWriter", "flush") | ("java/io/StringWriter", crate::vm::METHOD_CLOSE) => Some(Ok(None)),
        ("java/io/BufferedWriter", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() > 2 && (ctx.arg(2) as i32) <= 0 {
                return Some(Err("java.lang.IllegalArgumentException: Buffer size <= 0".to_string()));
            }

            let out_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_OUT.to_string(), out_id);
            }

            Some(Ok(None))
        }

        ("java/io/BufferedWriter", "write") => {
            let this_id = ctx.this();
            if let Err(e) = check_node_open(ctx.vm, this_id) {
                return Some(Err(e));
            }

            let text = match writer_text(ctx) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };

            Some(deliver_text(ctx.vm, this_id, &text).map(|_| None))
        }

        ("java/io/BufferedWriter", "newLine") => {
            let this_id = ctx.this();
            if let Err(e) = check_node_open(ctx.vm, this_id) {
                return Some(Err(e));
            }

            Some(deliver_text(ctx.vm, this_id, "\n").map(|_| None))
        }

        ("java/io/StringReader", "<init>") => {
            let this_id = ctx.this();
            let str_id = ctx.arg(1);
            if ctx.vm.heap.get_string(str_id).is_none() {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("str".to_string(), str_id);
                fields.insert(crate::vm::FIELD_POS.to_string(), 0);
                fields.insert(crate::vm::FIELD_CLOSED.to_string(), 0);
            }

            Some(Ok(None))
        }

        ("java/io/StringReader", "read") => {
            let this_id = ctx.this();
            if stream_closed(ctx.vm, this_id) {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let mut char_buffer_id = 0u32;
            let mut char_buffer_pos = 0u32;
            let (dst_id, off, len) = if ctx.args.len() == 1 {
                (0, 0, 1)
            } else if ctx.sig.is_some_and(|sig| sig.contains("CharBuffer")) {
                let buffer_id = ctx.arg(1);
                let (hb, offset, pos, lim) = match ctx.vm.heap.get(buffer_id) {
                    Some(DalvikObject::Instance { fields, .. }) => (
                        fields.get("hb").copied().or_else(|| fields.get(crate::vm::FIELD_ARRAY).copied()).unwrap_or(0),
                        fields.get(crate::vm::FIELD_OFFSET).copied().or_else(|| fields.get("offset").copied()).unwrap_or(0),
                        fields.get(crate::vm::FIELD_POSITION).copied().or_else(|| fields.get("position").copied()).unwrap_or(0),
                        fields.get(crate::vm::FIELD_LIMIT).copied().or_else(|| fields.get("limit").copied()).unwrap_or(0),
                    ),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };
                if lim <= pos {
                    return Some(Ok(Some(0)));
                }
                char_buffer_id = buffer_id;
                char_buffer_pos = pos;
                (hb, (offset + pos) as usize, (lim - pos) as usize)
            } else {
                let dst_id = ctx.arg(1);
                let total = match ctx.vm.heap.get(dst_id) {
                    Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c.len(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };

                let (off, len) = if ctx.args.len() >= 4 {
                    match check_stream_range(ctx.arg(2), ctx.arg(3), total) {
                        Ok(v) => v,
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    (0, total)
                };

                if len == 0 {
                    return Some(Ok(Some(0)));
                }

                (dst_id, off, len)
            };

            let state = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let str_id = fields.get("str").copied().unwrap_or(0);
                let pos = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize;
                ctx.vm.heap.get_string(str_id).map(|s| (s.encode_utf16().collect::<Vec<u16>>(), pos))
            } else {
                None
            };

            let (units, pos) = match state {
                Some(v) => v,
                None => return Some(Err("java.io.IOException: Stream closed".to_string())),
            };

            if pos >= units.len() {
                return Some(Ok(Some(0xffffffff)));
            }

            if ctx.args.len() == 1 {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    set_field_u32(fields, crate::vm::FIELD_POS, (pos + 1) as u32);
                }

                return Some(Ok(Some(units[pos] as u64)));
            }

            let actual = len.min(units.len() - pos);
            if let Some(DalvikObject::Array { data: ArrayData::Char(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                dst[off..off + actual].copy_from_slice(&units[pos..pos + actual]);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_POS.to_string(), (pos + actual) as u32);
            }

            if char_buffer_id != 0
                && let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(char_buffer_id) {
                fields.insert("position".to_string(), char_buffer_pos + actual as u32);
                fields.insert(crate::vm::FIELD_POSITION.to_string(), char_buffer_pos + actual as u32);
            }

            Some(Ok(Some(actual as u64)))
        }

        ("java/io/StringReader", "skip") => {
            let this_id = ctx.this();
            if stream_closed(ctx.vm, this_id) {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let n = ctx.arg_u64(1) as i64;
            if n < 0 {
                return Some(Err("java.lang.IllegalArgumentException: skip value is negative".to_string()));
            }

            let mut skipped = 0u64;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let str_id = fields.get("str").copied().unwrap_or(0);
                let pos = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize;
                let total = ctx.vm.heap.get_string(str_id).map(|s| s.encode_utf16().count()).unwrap_or(0);
                skipped = (n as u64).min(total.saturating_sub(pos) as u64);

                if let Some(DalvikObject::Instance { fields: f2, .. }) = ctx.vm.heap.get_mut(this_id) {
                    f2.insert(crate::vm::FIELD_POS.to_string(), (pos as u64 + skipped) as u32);
                }
            }

            Some(Ok(Some(skipped)))
        }

        ("java/io/StringReader", "ready") => {
            let this_id = ctx.this();
            if stream_closed(ctx.vm, this_id) {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            Some(Ok(Some(1)))
        }

        ("java/io/Reader", "transferTo") => {
            let this_id = ctx.this();
            let writer_id = ctx.arg(1);
            if writer_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let buf_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("C"),
                data: ArrayData::Char(vec![0; 8192]),
            });
            let mut total = 0u64;
            loop {
                let read_result = if dex_override(ctx.vm, this_id, "read", "([CII)I") {
                    reader_override_read(ctx.vm, this_id, buf_id, 0, 8192)
                } else {
                    match crate::interp::invoke_instance_method_sig(ctx.vm, this_id, "read", &[buf_id, 0, 8192], Some("([CII)I")) {
                        Ok(value) => Ok(value as u32 as i32),
                        Err(e) => Err(e),
                    }
                };
                let count = match read_result {
                    Ok(count) => count,
                    Err(e) => return Some(Err(e)),
                };
                if count < 0 {
                    break;
                }
                if count == 0 {
                    break;
                }
                if let Err(e) = crate::interp::invoke_instance_method_sig(ctx.vm, writer_id, "write", &[buf_id, 0, count as u32], Some("([CII)V")) {
                    return Some(Err(e));
                }
                total += count as u64;
            }
            Some(Ok(Some(total)))
        }

        ("java/io/Reader", "read") => {
            let this_id = ctx.this();
            let clean = clean_class_name(ctx.vm, this_id);
            if ctx.sig != Some("([CII)I") && dex_override(ctx.vm, this_id, "read", "([CII)I") {
                if ctx.args.len() == 1 {
                    let buf_id = ctx.vm.heap.alloc(DalvikObject::Array {
                        element_type: crate::vm::intern_class_name("C"),
                        data: ArrayData::Char(vec![0; 1]),
                    });
                    return match reader_override_read(ctx.vm, this_id, buf_id, 0, 1) {
                        Ok(count) if count > 0 => {
                            let ch = match ctx.vm.heap.get(buf_id) {
                                Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c[0] as u64,
                                _ => 0,
                            };
                            Some(Ok(Some(ch)))
                        }
                        Ok(_) => Some(Ok(Some(0xffffffff))),
                        Err(e) => Some(Err(e)),
                    };
                }
                if ctx.sig.is_some_and(|sig| sig.contains("CharBuffer")) {
                    let buffer_id = ctx.arg(1);
                    let (hb, offset, pos, lim) = match ctx.vm.heap.get(buffer_id) {
                        Some(DalvikObject::Instance { fields, .. }) => (
                            fields.get("hb").copied().or_else(|| fields.get(crate::vm::FIELD_ARRAY).copied()).unwrap_or(0),
                            fields.get(crate::vm::FIELD_OFFSET).copied().or_else(|| fields.get("offset").copied()).unwrap_or(0),
                            fields.get(crate::vm::FIELD_POSITION).copied().or_else(|| fields.get("position").copied()).unwrap_or(0),
                            fields.get(crate::vm::FIELD_LIMIT).copied().or_else(|| fields.get("limit").copied()).unwrap_or(0),
                        ),
                        _ => return Some(Err("java.lang.NullPointerException".to_string())),
                    };
                    if lim <= pos {
                        return Some(Ok(Some(0)));
                    }
                    return match reader_override_read(ctx.vm, this_id, hb, (offset + pos) as usize, (lim - pos) as usize) {
                        Ok(count) => {
                            if count > 0
                                && let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(buffer_id) {
                                fields.insert("position".to_string(), pos + count as u32);
                                fields.insert(crate::vm::FIELD_POSITION.to_string(), pos + count as u32);
                            }
                            Some(Ok(Some(count as u32 as u64)))
                        }
                        Err(e) => Some(Err(e)),
                    };
                }
                let dst_id = ctx.arg(1);
                let total = match ctx.vm.heap.get(dst_id) {
                    Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c.len(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };
                let (off, len) = if ctx.args.len() >= 4 {
                    match check_stream_range(ctx.arg(2), ctx.arg(3), total) {
                        Ok(v) => v,
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    (0, total)
                };
                return match reader_override_read(ctx.vm, this_id, dst_id, off, len) {
                    Ok(count) => Some(Ok(Some(count as u32 as u64))),
                    Err(e) => Some(Err(e)),
                };
            }
            if clean == "java/io/BufferedReader" {
                // Share the readLine text position so read and
                // readLine interleave on one stream position.
                let in_id = match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_IN).copied().unwrap_or(0),
                    _ => 0,
                };
                let mut curr_in = in_id;
                while let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(curr_in) {
                    if fields.contains_key("str") || fields.contains_key(crate::vm::FIELD_BUF) {
                        break;
                    }
                    match fields.get(crate::vm::FIELD_IN) {
                        Some(&next_in) if next_in != 0 && next_in != curr_in => curr_in = next_in,
                        _ => break,
                    }
                }
                let text = match ctx.vm.heap.get(curr_in) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        if let Some(&str_id) = fields.get("str") {
                            ctx.vm.heap.get_string(str_id).map(|s| s.to_string())
                        } else if let Some(&buf_id) = fields.get(crate::vm::FIELD_BUF) {
                            match ctx.vm.heap.get(buf_id) {
                                Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => {
                                    let count = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(bytes.len() as u32) as usize;
                                    let total = count.min(bytes.len());
                                    let raw: Vec<u8> = bytes[..total].iter().map(|&b| b as u8).collect();
                                    Some(String::from_utf8_lossy(&raw).to_string())
                                }
                                _ => None,
                            }
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(full_text) = text {
                    let pos = match ctx.vm.heap.get(this_id) {
                        Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize,
                        _ => 0,
                    };
                    if pos >= full_text.len() {
                        return Some(Ok(Some(0xffffffff)));
                    }
                    let units: Vec<u16> = full_text[pos..].encode_utf16().collect();
                    if ctx.args.len() == 1 {
                        let consumed = full_text[pos..].chars().next().map(|c| c.len_utf8()).unwrap_or(0);
                        if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                            fields.insert(crate::vm::FIELD_POS.to_string(), (pos + consumed) as u32);
                        }
                        return Some(Ok(Some(units[0] as u64)));
                    }
                    let dst_id = ctx.arg(1);
                    let total = match ctx.vm.heap.get(dst_id) {
                        Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c.len(),
                        _ => return Some(Err("java.lang.NullPointerException".to_string())),
                    };
                    let (off, len) = if ctx.args.len() >= 4 {
                        match check_stream_range(ctx.arg(2), ctx.arg(3), total) {
                            Ok(v) => v,
                            Err(e) => return Some(Err(e)),
                        }
                    } else {
                        (0, total)
                    };
                    if len == 0 {
                        return Some(Ok(Some(0)));
                    }
                    let actual = len.min(units.len());
                    if let Some(DalvikObject::Array { data: ArrayData::Char(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                        dst[off..off + actual].copy_from_slice(&units[..actual]);
                    }
                    let mut consumed = 0usize;
                    let mut units_used = 0usize;
                    for c in full_text[pos..].chars() {
                        if units_used >= actual {
                            break;
                        }
                        units_used += c.len_utf16();
                        consumed += c.len_utf8();
                    }
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert(crate::vm::FIELD_POS.to_string(), (pos + consumed) as u32);
                    }
                    return Some(Ok(Some(actual as u64)));
                }
            }
            if clean != "java/io/StringReader" && clean != "java/io/InputStreamReader" && clean != "java/io/FileReader" {
                // Filter readers delegate to the wrapped reader.
                let in_id = match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_IN).copied().unwrap_or(0),
                    _ => 0,
                };
                if in_id != 0 && in_id != this_id {
                    let sig = ctx.sig.unwrap_or("()I");
                    return match crate::interp::invoke_instance_method_sig(ctx.vm, in_id, "read", &ctx.args[1..], Some(sig)) {
                        Ok(value) => Some(Ok(Some(value))),
                        Err(e) => Some(Err(e)),
                    };
                }
                return Some(Err(unsupported_stream_error(clean)));
            }

            if stream_closed(ctx.vm, this_id) {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }

            let mut char_buffer_id = 0u32;
            let mut char_buffer_pos = 0u32;
            let (dst_id, off, len) = if ctx.args.len() == 1 {
                (0, 0, 1)
            } else if ctx.sig.is_some_and(|sig| sig.contains("CharBuffer")) {
                let buffer_id = ctx.arg(1);
                let (hb, offset, pos, lim) = match ctx.vm.heap.get(buffer_id) {
                    Some(DalvikObject::Instance { fields, .. }) => (
                        fields.get("hb").copied().or_else(|| fields.get(crate::vm::FIELD_ARRAY).copied()).unwrap_or(0),
                        fields.get(crate::vm::FIELD_OFFSET).copied().or_else(|| fields.get("offset").copied()).unwrap_or(0),
                        fields.get(crate::vm::FIELD_POSITION).copied().or_else(|| fields.get("position").copied()).unwrap_or(0),
                        fields.get(crate::vm::FIELD_LIMIT).copied().or_else(|| fields.get("limit").copied()).unwrap_or(0),
                    ),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };
                if lim <= pos {
                    return Some(Ok(Some(0)));
                }
                char_buffer_id = buffer_id;
                char_buffer_pos = pos;
                (hb, (offset + pos) as usize, (lim - pos) as usize)
            } else {
                let dst_id = ctx.arg(1);
                let total = match ctx.vm.heap.get(dst_id) {
                    Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => c.len(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };

                let (off, len) = if ctx.args.len() >= 4 {
                    match check_stream_range(ctx.arg(2), ctx.arg(3), total) {
                        Ok(v) => v,
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    (0, total)
                };

                if len == 0 {
                    return Some(Ok(Some(0)));
                }

                (dst_id, off, len)
            };

            if clean == "java/io/StringReader" {
                let state = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    let str_id = fields.get("str").copied().unwrap_or(0);
                    let pos = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize;
                    ctx.vm.heap.get_string(str_id).map(|s| (s.encode_utf16().collect::<Vec<u16>>(), pos))
                } else {
                    None
                };

                let (units, pos) = match state {
                    Some(v) => v,
                    None => return Some(Err("java.io.IOException: Stream closed".to_string())),
                };

                if pos >= units.len() {
                    return Some(Ok(Some(0xffffffff)));
                }

                if ctx.args.len() == 1 {
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        set_field_u32(fields, crate::vm::FIELD_POS, (pos + 1) as u32);
                    }

                    return Some(Ok(Some(units[pos] as u64)));
                }

                let actual = len.min(units.len() - pos);
                if let Some(DalvikObject::Array { data: ArrayData::Char(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                    dst[off..off + actual].copy_from_slice(&units[pos..pos + actual]);
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert(crate::vm::FIELD_POS.to_string(), (pos + actual) as u32);
                }

                if char_buffer_id != 0
                    && let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(char_buffer_id) {
                    fields.insert("position".to_string(), char_buffer_pos + actual as u32);
                    fields.insert(crate::vm::FIELD_POSITION.to_string(), char_buffer_pos + actual as u32);
                }

                return Some(Ok(Some(actual as u64)));
            }

            let (units_id, dpos, units_len) = match isr_fill(ctx, this_id) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            if dpos >= units_len {
                return Some(Ok(Some(0xffffffff)));
            }

            if ctx.args.len() == 1 {
                let unit = match ctx.vm.heap.get(units_id) {
                    Some(DalvikObject::Array { data: ArrayData::Char(u), .. }) => u[dpos] as u64,
                    _ => 0,
                };

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("dpos".to_string(), (dpos + 1) as u32);
                }

                return Some(Ok(Some(unit)));
            }

            let actual = len.min(units_len - dpos);
            let slice: Vec<u16> = match ctx.vm.heap.get(units_id) {
                Some(DalvikObject::Array { data: ArrayData::Char(u), .. }) => u[dpos..dpos + actual].to_vec(),
                _ => Vec::new(),
            };

            if let Some(DalvikObject::Array { data: ArrayData::Char(dst), .. }) = ctx.vm.heap.get_mut(dst_id) {
                dst[off..off + actual].copy_from_slice(&slice[..actual]);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("dpos".to_string(), (dpos + actual) as u32);
            }

            if char_buffer_id != 0
                && let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(char_buffer_id) {
                fields.insert("position".to_string(), char_buffer_pos + actual as u32);
                fields.insert(crate::vm::FIELD_POSITION.to_string(), char_buffer_pos + actual as u32);
            }

            Some(Ok(Some(actual as u64)))
        }

        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_range_bounds() {
        assert_eq!(check_stream_range(1, 2, 3).unwrap(), (1, 2));
        assert!(check_stream_range(u32::MAX, 0, 3).is_err());
        assert!(check_stream_range(2, 2, 3).is_err());
        assert_eq!(check_stream_range(3, 0, 3).unwrap(), (3, 0));
    }

    #[test]
    fn append_range_bounds() {
        assert_eq!(check_append_range(1, 3, 3).unwrap(), (1, 3));
        assert!(check_append_range(2, 1, 3).is_err());
        assert!(check_append_range(0, 4, 3).is_err());
        assert!(check_append_range(u32::MAX, 1, 3).is_err());
    }

    #[test]
    fn pushback_capacity() {
        assert!(pushback_capacity_ok(1, 2, 3));
        assert!(!pushback_capacity_ok(2, 2, 3));
        assert!(pushback_capacity_ok(0, 0, 1));
    }

    #[test]
    fn unsupported_stream_classes() {
        assert!(is_unsupported_stream_class("java/io/PipedInputStream"));
        assert!(is_unsupported_stream_class("java/io/ObjectOutputStream"));
        assert!(!is_unsupported_stream_class("java/io/ByteArrayInputStream"));
        assert!(!is_unsupported_stream_class("java/io/FileOutputStream"));
    }

    #[test]
    fn write_utf_limit() {
        assert_eq!(write_utf_bytes("ab").unwrap(), vec![0, 2, b'a', b'b']);
        assert!(write_utf_bytes(&"a".repeat(65535)).is_ok());
        assert!(write_utf_bytes(&"a".repeat(65536)).is_err());
    }
}
