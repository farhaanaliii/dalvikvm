use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use crate::native::common::{field_u32, set_field, to_i8_vec, to_u8_vec};
use crate::native::call::NativeCall;
use crate::vm::{ArrayData, DalvikObject, Vm};

// Handles live in guest-visible fields, so they must be unguessable
// tokens, not sequential ids a guest in another Vm can forge. Each
// entry also records its owning Vm; lookups through a different Vm
// miss. The owner key is the Vm address: if a Vm is dropped with
// sockets still open and a new Vm lands on the same address, the
// random token is still required to reach the entry.
static HANDLE_COUNTER: AtomicU64 = AtomicU64::new(1);
static SOCKETS: LazyLock<Mutex<HashMap<u32, (usize, Arc<Mutex<TcpStream>>)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static LISTENERS: LazyLock<Mutex<HashMap<u32, (usize, Arc<Mutex<TcpListener>>)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn next_handle() -> u32 {
    loop {
        let counter = HANDLE_COUNTER.fetch_add(1, Ordering::SeqCst);
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u64(counter);
        hasher.write_u32(std::process::id());
        let handle = (hasher.finish() >> 32) as u32 ^ hasher.finish() as u32;
        if handle == 0 {
            continue;
        }

        let in_sockets = SOCKETS.lock().map(|map| map.contains_key(&handle)).unwrap_or(false);
        let in_listeners = LISTENERS.lock().map(|map| map.contains_key(&handle)).unwrap_or(false);
        if !in_sockets && !in_listeners {
            return handle;
        }
    }
}

fn vm_key(vm: &Vm) -> usize {
    vm as *const Vm as usize
}

fn lookup_socket(vm: &Vm, handle: u32) -> Option<Arc<Mutex<TcpStream>>> {
    let guard = SOCKETS.lock().ok()?;
    match guard.get(&handle) {
        Some((owner, stream)) if *owner == vm_key(vm) => Some(stream.clone()),
        _ => None,
    }
}

fn lookup_listener(vm: &Vm, handle: u32) -> Option<Arc<Mutex<TcpListener>>> {
    let guard = LISTENERS.lock().ok()?;
    match guard.get(&handle) {
        Some((owner, listener)) if *owner == vm_key(vm) => Some(listener.clone()),
        _ => None,
    }
}

fn close_socket_handle_for(vm: &Vm, handle: u32) {
    if let Ok(mut map) = SOCKETS.lock() {
        if map.get(&handle).map_or(false, |(owner, _)| *owner == vm_key(vm)) {
            map.remove(&handle);
        }
    }

    if let Ok(mut map) = LISTENERS.lock() {
        if map.get(&handle).map_or(false, |(owner, _)| *owner == vm_key(vm)) {
            map.remove(&handle);
        }
    }
}

pub fn close_socket_handle(handle: u32) {
    if let Ok(mut map) = SOCKETS.lock() {
        map.remove(&handle);
    }

    if let Ok(mut map) = LISTENERS.lock() {
        map.remove(&handle);
    }
}

pub fn flush_socket_stream(handle: u32) -> Result<(), String> {
    let s = {
        let guard = SOCKETS.lock().map_err(|e| e.to_string())?;
        guard.get(&handle).map(|(_, stream)| stream.clone())
    };

    match s {
        Some(stream_arc) => {
            let mut stream = stream_arc.lock().map_err(|e| e.to_string())?;
            stream.flush().map_err(|e| format!("java.io.IOException: {}", e))
        }
        None => Err("java.io.IOException: Socket is closed".to_string()),
    }
}

fn socket_io_error(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => format!("java.net.SocketTimeoutException: {}", e),
        std::io::ErrorKind::ConnectionRefused => format!("java.net.ConnectException: {}", e),
        _ => format!("java.io.IOException: {}", e),
    }
}



fn string_field(vm: &Vm, id: u32, name: &str) -> Option<String> {
    let value_id = field_u32(vm, id, name);
    vm.heap.get_string(value_id).map(|s| s.to_string())
}

fn strip_request_header(vm: &mut Vm, conn_id: u32, name: &str) {
    let count = field_u32(vm, conn_id, "req_hdr_count").min(MAX_REQUEST_HEADERS);
    let mut kept: Vec<(u32, u32)> = Vec::new();
    for i in 0..count {
        let k_id = field_u32(vm, conn_id, &format!("req_hdr_k_{}", i));
        let v_id = field_u32(vm, conn_id, &format!("req_hdr_v_{}", i));
        let key = vm.heap.get_string(k_id).unwrap_or("");
        if !key.eq_ignore_ascii_case(name) {
            kept.push((k_id, v_id));
        }
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(conn_id) {
        for (i, (k_id, v_id)) in kept.iter().enumerate() {
            fields.insert(format!("req_hdr_k_{}", i), *k_id);
            fields.insert(format!("req_hdr_v_{}", i), *v_id);
        }

        fields.insert("req_hdr_count".to_string(), kept.len() as u32);
    }
}

fn header_content_length(vm: &Vm, conn_id: u32) -> i64 {
    if field_u32(vm, conn_id, "hdrContentLengthSet") == 0 {
        return -1;
    }

    let lo = field_u32(vm, conn_id, "hdrContentLengthLo") as u64;
    let hi = field_u32(vm, conn_id, "hdrContentLengthHi") as u64;
    ((hi << 32) | lo) as i64
}

fn ensure_connected(vm: &mut Vm, conn_id: u32) -> Result<(), String> {
    if field_u32(vm, conn_id, "connected") == 0 {
        execute_connection(vm, conn_id)?;
    }

    Ok(())
}

fn check_stream_bounds(total: usize, off: i32, len: i32) -> Result<(usize, usize), String> {
    if off < 0 || len < 0 || off as usize > total || len as usize > total - off as usize {
        return Err(format!("java.lang.IndexOutOfBoundsException: off {} len {} array length {}", off, len, total));
    }

    Ok((off as usize, len as usize))
}

fn validate_timeout(timeout: i32) -> Result<u32, String> {
    if timeout < 0 {
        Err(format!("java.lang.IllegalArgumentException: timeout value is negative: {}", timeout))
    } else {
        Ok(timeout as u32)
    }
}

const DEFAULT_BACKLOG: i32 = 50;
const DEFAULT_CHUNK_LENGTH: i32 = 1024;

#[cfg_attr(not(unix), allow(dead_code))]
fn normalize_backlog(backlog: i32) -> i32 {
    if backlog <= 0 {
        DEFAULT_BACKLOG
    } else {
        backlog
    }
}

#[cfg(unix)]
fn apply_backlog(listener: &TcpListener, backlog: i32) -> Result<(), String> {
    use std::os::unix::io::AsRawFd;

    unsafe extern "C" {
        fn listen(fd: i32, backlog: i32) -> i32;
    }

    // SAFETY: the fd is borrowed from a live TcpListener for the call,
    // and listen only adjusts the pending-connection queue length of
    // the already-bound socket. It neither takes ownership nor
    // retains the fd.
    let rc = unsafe { listen(listener.as_raw_fd(), normalize_backlog(backlog)) };
    if rc != 0 {
        return Err(format!("java.net.SocketException: {}", std::io::Error::last_os_error()));
    }

    Ok(())
}

#[cfg(not(unix))]
fn apply_backlog(_listener: &TcpListener, _backlog: i32) -> Result<(), String> {
    Ok(())
}

fn accept_with_timeout(listener: &TcpListener, timeout_ms: u32, is_closed: impl Fn() -> bool) -> Result<(TcpStream, SocketAddr), String> {
    listener.set_nonblocking(true).map_err(|e| format!("java.io.IOException: {}", e))?;
    let deadline = if timeout_ms > 0 {
        Some(std::time::Instant::now() + Duration::from_millis(timeout_ms as u64))
    } else {
        None
    };

    let result = loop {
        match listener.accept() {
            Ok(pair) => break Ok(pair),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if is_closed() {
                    break Err("java.net.SocketException: Socket is closed".to_string());
                }

                let wait = match deadline {
                    Some(deadline) => {
                        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                        if remaining.is_zero() {
                            break Err("java.net.SocketTimeoutException: Accept timed out".to_string());
                        }

                        remaining.min(Duration::from_millis(5))
                    }
                    None => Duration::from_millis(5),
                };

                std::thread::sleep(wait);
            }
            Err(e) => {
                if is_closed() {
                    break Err("java.net.SocketException: Socket is closed".to_string());
                }

                break Err(format!("java.io.IOException: {}", e));
            }
        }
    };

    let _ = listener.set_nonblocking(false);
    if let Ok((stream, _)) = &result {
        let _ = stream.set_nonblocking(false);
    }

    result
}

fn frame_http_body(body: &[u8], chunk_length: Option<i32>, fixed_length: Option<i64>, do_output: bool) -> Result<(Option<String>, Vec<u8>), String> {
    if let Some(chunk_length) = chunk_length {
        let chunk_size = if chunk_length <= 0 { DEFAULT_CHUNK_LENGTH } else { chunk_length } as usize;
        let mut framed = Vec::new();
        for chunk in body.chunks(chunk_size) {
            framed.extend_from_slice(format!("{:x}\r\n", chunk.len()).as_bytes());
            framed.extend_from_slice(chunk);
            framed.extend_from_slice(b"\r\n");
        }

        framed.extend_from_slice(b"0\r\n\r\n");
        return Ok((Some("Transfer-Encoding: chunked\r\n".to_string()), framed));
    }

    if let Some(fixed_length) = fixed_length {
        if (body.len() as i64) < fixed_length {
            return Err("java.io.IOException: insufficient data written".to_string());
        }

        if (body.len() as i64) > fixed_length {
            return Err("java.io.IOException: too many bytes written".to_string());
        }

        return Ok((Some(format!("Content-Length: {}\r\n", fixed_length)), body.to_vec()));
    }

    if do_output || !body.is_empty() {
        return Ok((Some(format!("Content-Length: {}\r\n", body.len())), body.to_vec()));
    }

    Ok((None, Vec::new()))
}

pub fn read_socket_stream(
    vm: &mut Vm,
    handle: u32,
    args: &[u32],
) -> Result<Option<u64>, String> {
    let stream_arc = match lookup_socket(vm, handle) {
        Some(st) => st,
        None => return Err("java.net.SocketException: Socket is closed".to_string()),
    };

    if args.len() > 1 {
        let arr_id = args[1];
        if arr_id == 0 {
            return Err("java.lang.NullPointerException".to_string());
        }

        let total = match vm.heap.get(arr_id) {
            Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
            _ => return Err("java.lang.IllegalArgumentException: buffer is not a byte array".to_string()),
        };

        let (off, len) = if args.len() >= 4 {
            check_stream_bounds(total, args[2] as i32, args[3] as i32)?
        } else {
            (0, total)
        };

        if len == 0 {
            return Ok(Some(0));
        }

        let mut tmp = vec![0u8; len];
        let n = {
            let mut stream = stream_arc.lock().map_err(|e| e.to_string())?;
            match stream.read(&mut tmp) {
                Ok(0) => return Ok(Some(0xFFFFFFFF)),
                Ok(n) => n,
                Err(e) => return Err(socket_io_error(&e)),
            }
        };

        if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get_mut(arr_id) {
            for i in 0..n {
                b[off + i] = tmp[i] as i8;
            }
        }

        return Ok(Some(n as u64));
    }

    let mut stream = stream_arc.lock().map_err(|e| e.to_string())?;
    let mut buf = [0u8; 1];
    match stream.read(&mut buf) {
        Ok(0) => Ok(Some(0xFFFFFFFF)),
        Ok(1) => Ok(Some(buf[0] as u64)),
        Ok(_) => Ok(Some(0xFFFFFFFF)),
        Err(e) => Err(socket_io_error(&e)),
    }
}

pub fn write_socket_stream(
    vm: &Vm,
    handle: u32,
    args: &[u32],
) -> Result<Option<u64>, String> {
    let stream_arc = match lookup_socket(vm, handle) {
        Some(st) => st,
        None => return Err("java.net.SocketException: Socket is closed".to_string()),
    };

    if args.len() <= 1 {
        return Ok(None);
    }

    let arg1 = args[1];
    let is_array = matches!(vm.heap.get(arg1), Some(DalvikObject::Array { data: ArrayData::Byte(_), .. }));
    if is_array || args.len() >= 4 {
        if arg1 == 0 {
            return Err("java.lang.NullPointerException".to_string());
        }

        let slice: Vec<u8> = match vm.heap.get(arg1) {
            Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => {
                let (off, len) = if args.len() >= 4 {
                    check_stream_bounds(bytes.len(), args[2] as i32, args[3] as i32)?
                } else {
                    (0, bytes.len())
                };

                bytes[off..off + len].iter().map(|&b| b as u8).collect()
            }
            _ => return Err("java.lang.IllegalArgumentException: buffer is not a byte array".to_string()),
        };

        let mut stream = stream_arc.lock().map_err(|e| e.to_string())?;
        stream.write_all(&slice).map_err(|e| socket_io_error(&e))?;
    } else {
        let mut stream = stream_arc.lock().map_err(|e| e.to_string())?;
        stream.write_all(&[arg1 as u8]).map_err(|e| socket_io_error(&e))?;
    }

    Ok(None)
}

#[derive(Clone, Debug)]
struct ParsedUrl {
    protocol: String,
    authority: Option<String>,
    host: String,
    port: i32,
    path: String,
    query: Option<String>,
    ref_part: Option<String>,
}

impl ParsedUrl {
    fn external_form(&self) -> String {
        let mut out = format!("{}:", self.protocol);
        if let Some(authority) = &self.authority {
            out.push_str("//");
            out.push_str(authority);
        }

        out.push_str(&self.path);
        if let Some(query) = &self.query {
            out.push('?');
            out.push_str(query);
        }

        if let Some(ref_part) = &self.ref_part {
            out.push('#');
            out.push_str(ref_part);
        }

        out
    }
}

fn is_known_protocol(protocol: &str) -> bool {
    matches!(protocol, "http" | "https" | "ftp" | "file" | "jar" | "mailto")
}

fn valid_scheme(scheme: &str) -> bool {
    let mut chars = scheme.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }

    chars.all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
}

fn split_scheme(spec: &str) -> Option<(&str, &str)> {
    let colon = spec.find(':')?;
    let scheme = &spec[..colon];
    if scheme.contains('/') || scheme.contains('?') || scheme.contains('#') || !valid_scheme(scheme) {
        return None;
    }

    Some((scheme, &spec[colon + 1..]))
}

fn validate_port(port: i32) -> Result<u16, String> {
    if (0..=65535).contains(&port) {
        Ok(port as u16)
    } else {
        Err(format!("java.lang.IllegalArgumentException: port out of range: {}", port))
    }
}

fn validate_url_port(port: i32) -> Result<i32, String> {
    if port == -1 || (0..=65535).contains(&port) {
        Ok(port)
    } else {
        Err(format!("java.net.MalformedURLException: Invalid port number: {}", port))
    }
}

fn parse_authority(authority: &str) -> Result<(String, i32), String> {
    let host_port = match authority.rfind('@') {
        Some(idx) => &authority[idx + 1..],
        None => authority,
    };

    let (host, port_str) = if let Some(rest) = host_port.strip_prefix('[') {
        let close = rest.find(']').ok_or_else(|| "java.net.MalformedURLException: Invalid host".to_string())?;
        let host = &host_port[..close + 2];
        let tail = &host_port[close + 2..];
        if tail.is_empty() {
            (host, None)
        } else if let Some(port) = tail.strip_prefix(':') {
            (host, Some(port))
        } else {
            return Err("java.net.MalformedURLException: Invalid authority".to_string());
        }
    } else if let Some(colon) = host_port.rfind(':') {
        (&host_port[..colon], Some(&host_port[colon + 1..]))
    } else {
        (host_port, None)
    };

    let port = match port_str {
        None | Some("") => -1,
        Some(s) if s.bytes().all(|b| b.is_ascii_digit()) => {
            let value: i64 = s.parse().map_err(|_| format!("java.net.MalformedURLException: Invalid port number: {}", s))?;
            if value > 65535 {
                return Err(format!("java.net.MalformedURLException: Invalid port number: {}", s));
            }

            value as i32
        }
        Some(s) => return Err(format!("java.net.MalformedURLException: Invalid port number: {}", s)),
    };

    Ok((host.to_string(), port))
}

fn parse_url(spec: &str) -> Result<ParsedUrl, String> {
    let spec = spec.trim();
    let (raw_protocol, rest) = match split_scheme(spec) {
        Some(pair) => pair,
        None => {
            return Err(match spec.find(':') {
                Some(colon) if !spec[..colon].contains('/') && !spec[..colon].contains('?') && !spec[..colon].contains('#') => {
                    format!("java.net.MalformedURLException: unknown protocol: {}", &spec[..colon])
                }
                _ => format!("java.net.MalformedURLException: no protocol: {}", spec),
            });
        }
    };

    let protocol = raw_protocol.to_ascii_lowercase();
    if !is_known_protocol(&protocol) {
        return Err(format!("java.net.MalformedURLException: unknown protocol: {}", protocol));
    }

    let (rest_no_ref, ref_part) = if let Some(idx) = rest.find('#') {
        (&rest[..idx], Some(rest[idx + 1..].to_string()))
    } else {
        (rest, None)
    };

    let (rest_no_query, query) = if let Some(idx) = rest_no_ref.find('?') {
        (&rest_no_ref[..idx], Some(rest_no_ref[idx + 1..].to_string()))
    } else {
        (rest_no_ref, None)
    };

    let (authority, host, port, path) = if let Some(after_slashes) = rest_no_query.strip_prefix("//") {
        let (authority, p) = if let Some(slash_idx) = after_slashes.find('/') {
            (&after_slashes[..slash_idx], &after_slashes[slash_idx..])
        } else {
            (after_slashes, "")
        };

        let (h, pt) = parse_authority(authority)?;
        if matches!(protocol.as_str(), "http" | "https" | "ftp") && h.is_empty() {
            return Err("java.net.MalformedURLException: no host".to_string());
        }

        (Some(authority.to_string()), h, pt, p.to_string())
    } else {
        (None, String::new(), -1, rest_no_query.to_string())
    };

    Ok(ParsedUrl {
        protocol,
        authority,
        host,
        port,
        path,
        query,
        ref_part,
    })
}

fn remove_dot_segments(path: &str) -> String {
    let absolute = path.starts_with('/');
    let trailing_slash = path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..");
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            _ => segments.push(segment),
        }
    }

    let mut out = if absolute { "/".to_string() } else { String::new() };
    out.push_str(&segments.join("/"));
    if trailing_slash && !out.ends_with('/') {
        out.push('/');
    }

    if out.is_empty() && absolute {
        out.push('/');
    }

    out
}

fn resolve_url(context: &ParsedUrl, spec: &str) -> Result<ParsedUrl, String> {
    let spec = spec.trim();
    if let Some((scheme, rest)) = split_scheme(spec) {
        if !scheme.eq_ignore_ascii_case(&context.protocol) {
            return parse_url(spec);
        }

        return resolve_url(context, rest);
    }

    let (rest_no_ref, ref_part) = match spec.find('#') {
        Some(idx) => (&spec[..idx], Some(spec[idx + 1..].to_string())),
        None => (spec, None),
    };
    let (rest_no_query, query) = match rest_no_ref.find('?') {
        Some(idx) => (&rest_no_ref[..idx], Some(rest_no_ref[idx + 1..].to_string())),
        None => (rest_no_ref, None),
    };

    if let Some(after_slashes) = rest_no_query.strip_prefix("//") {
        let absolute = format!("{}://{}{}", context.protocol, after_slashes, match &query {
            Some(q) => format!("?{}", q),
            None => String::new(),
        });
        let mut parsed = parse_url(&absolute)?;
        parsed.path = remove_dot_segments(&parsed.path);
        parsed.ref_part = ref_part;
        return Ok(parsed);
    }

    let mut resolved = context.clone();
    resolved.ref_part = ref_part;
    if rest_no_query.is_empty() {
        if query.is_some() {
            resolved.query = query;
        } else if spec.is_empty() || spec.starts_with('#') {
            if spec.is_empty() {
                resolved.ref_part = None;
            }
        } else {
            resolved.query = None;
        }

        return Ok(resolved);
    }

    resolved.query = query;
    if rest_no_query.starts_with('/') {
        resolved.path = remove_dot_segments(rest_no_query);
    } else {
        let base_dir = match context.path.rfind('/') {
            Some(idx) => &context.path[..idx + 1],
            None => "",
        };
        resolved.path = remove_dot_segments(&format!("{}{}", base_dir, rest_no_query));
    }

    Ok(resolved)
}

fn store_url_fields(vm: &mut Vm, this_id: u32, parsed: &ParsedUrl) {
    let spec_id = vm.heap.alloc_string(&parsed.external_form());
    let proto_id = vm.heap.alloc_string(&parsed.protocol);
    let authority_id = parsed.authority.as_ref().map(|a| vm.heap.alloc_string(a)).unwrap_or(0);
    let host_id = vm.heap.alloc_string(&parsed.host);
    let path_id = vm.heap.alloc_string(&parsed.path);
    let q_id = parsed.query.as_ref().map(|q| vm.heap.alloc_string(q)).unwrap_or(0);
    let ref_id = parsed.ref_part.as_ref().map(|r| vm.heap.alloc_string(r)).unwrap_or(0);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.insert("spec".to_string(), spec_id);
        fields.insert("protocol".to_string(), proto_id);
        fields.insert("authority".to_string(), authority_id);
        fields.insert("host".to_string(), host_id);
        fields.insert("port".to_string(), parsed.port as u32);
        fields.insert(crate::vm::FIELD_PATH.to_string(), path_id);
        fields.insert("query".to_string(), q_id);
        fields.insert("ref".to_string(), ref_id);
    }
}

fn alloc_url(vm: &mut Vm, parsed: &ParsedUrl) -> u32 {
    let id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/net/URL;"),
        fields: crate::hash::InternalMap::default().into(),
    });
    store_url_fields(vm, id, parsed);
    id
}

fn url_fields(vm: &Vm, url_id: u32) -> Option<ParsedUrl> {
    let instance = match vm.heap.get(url_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields,
        _ => return None,
    };
    let authority_id = instance.get("authority").copied().unwrap_or(0);
    let query_id = instance.get("query").copied().unwrap_or(0);
    let ref_id = instance.get("ref").copied().unwrap_or(0);

    Some(ParsedUrl {
        protocol: string_field(vm, url_id, "protocol").unwrap_or_default(),
        authority: vm.heap.get_string(authority_id).map(|s| s.to_string()),
        host: string_field(vm, url_id, "host").unwrap_or_default(),
        port: instance.get("port").copied().unwrap_or(u32::MAX) as i32,
        path: string_field(vm, url_id, crate::vm::FIELD_PATH).unwrap_or_default(),
        query: vm.heap.get_string(query_id).map(|s| s.to_string()),
        ref_part: vm.heap.get_string(ref_id).map(|s| s.to_string()),
    })
}

const MAX_REQUEST_HEADERS: u32 = 1024;
const MAX_RESPONSE_HEADERS: usize = 1024;
// Responses are buffered whole in the guest heap, so bound the buffer
// and fail visibly instead of letting a server or file OOM the host.
const MAX_BUFFERED_RESPONSE_BYTES: u64 = 32 * 1024 * 1024;

fn validate_header(name: &str, value: &str) -> Result<(), String> {
    let name_ok = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
    if !name_ok {
        return Err(format!("java.lang.IllegalArgumentException: Illegal character(s) in message header name: {:?}", name));
    }

    if value.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f) {
        return Err("java.lang.IllegalArgumentException: Illegal character(s) in message header value".to_string());
    }

    Ok(())
}

fn validate_http_request(method: &str, host: &str, target: &str, headers: &[(String, String)]) -> Result<(), String> {
    match method {
        "GET" | "POST" | "HEAD" | "OPTIONS" | "PUT" | "DELETE" | "TRACE" => {}
        _ => return Err(format!("java.net.ProtocolException: Invalid HTTP method: {:?}", method)),
    }

    if host.is_empty() || host.bytes().any(|b| b <= 0x20 || b == 0x7f || b == b'/' || b == b'\\') {
        return Err(format!("java.net.MalformedURLException: Invalid host: {:?}", host));
    }

    if target.is_empty() || target.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return Err("java.net.MalformedURLException: Illegal character(s) in request target".to_string());
    }

    for (name, value) in headers {
        validate_header(name, value)?;
    }

    Ok(())
}

fn decode_chunked(body: &[u8]) -> Result<Vec<u8>, String> {
    let invalid = || "java.io.IOException: Invalid chunked encoding".to_string();
    let mut result = Vec::new();
    let mut cursor = 0;

    loop {
        let line_end = body[cursor..].windows(2).position(|w| w == b"\r\n").map(|p| cursor + p).ok_or_else(invalid)?;
        let line = std::str::from_utf8(&body[cursor..line_end]).map_err(|_| invalid())?;
        let hex_str = line.split(';').next().unwrap_or("").trim();
        if hex_str.is_empty() || !hex_str.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid());
        }

        let chunk_size = usize::from_str_radix(hex_str, 16).map_err(|_| invalid())?;
        let chunk_start = line_end + 2;
        if chunk_size == 0 {
            return Ok(result);
        }

        let chunk_end = chunk_start.checked_add(chunk_size).ok_or_else(invalid)?;
        let next = chunk_end.checked_add(2).ok_or_else(invalid)?;
        if next > body.len() || &body[chunk_end..next] != b"\r\n" {
            return Err(invalid());
        }

        result.extend_from_slice(&body[chunk_start..chunk_end]);
        cursor = next;
    }
}

struct HttpResponse {
    code: i32,
    message: String,
    status_line: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    content_length: Option<i64>,
}

impl HttpResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

fn parse_http_response(raw: &[u8], is_head: bool) -> Result<HttpResponse, String> {
    let (headers_bytes, body_bytes) = if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
        (&raw[..pos], &raw[pos + 4..])
    } else if let Some(pos) = raw.windows(2).position(|w| w == b"\n\n") {
        (&raw[..pos], &raw[pos + 2..])
    } else {
        return Err("java.io.IOException: Invalid HTTP response".to_string());
    };

    let headers_str = String::from_utf8_lossy(headers_bytes);
    let mut lines = headers_str.lines();
    let status_line = lines.next().unwrap_or("");
    let mut parts = status_line.split_whitespace();
    let http_ver = parts.next().unwrap_or("");
    if !http_ver.starts_with("HTTP/") {
        return Err(format!("java.io.IOException: Invalid HTTP response: {:?}", status_line));
    }

    let status_code = parts.next().and_then(|s| s.parse::<i32>().ok()).filter(|c| (100..=999).contains(c))
        .ok_or_else(|| format!("java.io.IOException: Invalid HTTP response: {:?}", status_line))?;
    let reason_phrase = parts.collect::<Vec<_>>().join(" ");

    let mut headers = Vec::new();
    let mut is_chunked = false;
    let mut content_length: Option<i64> = None;

    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if headers.len() >= MAX_RESPONSE_HEADERS {
                return Err("java.io.IOException: too many response headers".to_string());
            }

            let key = k.trim().to_string();
            let val = v.trim().to_string();

            if key.eq_ignore_ascii_case("transfer-encoding") && val.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            }

            if key.eq_ignore_ascii_case("content-length") {
                let parsed = val.parse::<i64>().map_err(|_| "java.io.IOException: Invalid Content-Length".to_string())?;
                if parsed < 0 {
                    return Err("java.io.IOException: Invalid Content-Length".to_string());
                }

                if let Some(existing) = content_length {
                    if existing != parsed {
                        return Err("java.io.IOException: Invalid Content-Length".to_string());
                    }
                }

                content_length = Some(parsed);
            }

            headers.push((key, val));
        }
    }

    if (100..200).contains(&status_code) && status_code != 101 {
        if body_bytes.is_empty() {
            return Err("java.io.IOException: Truncated HTTP response".to_string());
        }

        return parse_http_response(body_bytes, is_head);
    }

    let no_body = is_head || status_code == 101 || status_code == 204 || status_code == 304;
    let final_body = if no_body {
        Vec::new()
    } else if is_chunked {
        decode_chunked(body_bytes)?
    } else if let Some(len) = content_length {
        let len = usize::try_from(len).map_err(|_| "java.io.IOException: Invalid Content-Length".to_string())?;
        if body_bytes.len() < len {
            return Err("java.io.IOException: Truncated HTTP response".to_string());
        }

        body_bytes[..len].to_vec()
    } else {
        body_bytes.to_vec()
    };

    Ok(HttpResponse {
        code: status_code,
        message: reason_phrase,
        status_line: status_line.to_string(),
        headers,
        body: final_body,
        content_length,
    })
}

fn redirect_target(current: &ParsedUrl, method: &str, response: &HttpResponse, follow: bool) -> Option<ParsedUrl> {
    if !follow || !matches!(method, "GET" | "HEAD") || !matches!(response.code, 301 | 302 | 303 | 307) {
        return None;
    }

    let location = response.header("location")?;
    let target = resolve_url(current, location).ok()?;
    if target.protocol != current.protocol {
        return None;
    }

    Some(target)
}

static FOLLOW_REDIRECTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
const MAX_REDIRECTS: u32 = 20;

fn execute_connection(vm: &mut Vm, conn_id: u32) -> Result<(), String> {
    let url_id = match vm.heap.get(conn_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_URL).copied().unwrap_or(0),
        _ => return Err("java.lang.NullPointerException".to_string()),
    };

    let url = match url_fields(vm, url_id) {
        Some(url) => url,
        None => return Err("java.lang.NullPointerException".to_string()),
    };
    let protocol = url.protocol.clone();
    let path = url.path.clone();
    let spec = url.external_form();

    if protocol == "file" {
        let clean_path = path.strip_prefix('/').unwrap_or(&path);
        let mut file = std::fs::File::open(clean_path)
            .or_else(|_| std::fs::File::open(&path))
            .map_err(|e| format!("java.io.FileNotFoundException: {}", e))?;
        let mut bytes = Vec::new();
        std::io::Read::by_ref(&mut file).take(MAX_BUFFERED_RESPONSE_BYTES + 1).read_to_end(&mut bytes)
            .map_err(|e| format!("java.io.IOException: {}", e))?;
        if bytes.len() as u64 > MAX_BUFFERED_RESPONSE_BYTES {
            return Err("java.io.IOException: response too large to buffer".to_string());
        }

        let len = bytes.len();
        let arr_id = vm.heap.alloc(DalvikObject::Array {
            element_type: crate::vm::intern_class_name("B"),
            data: ArrayData::Byte(to_i8_vec(&bytes)),
        });

        let mut stream_fields = crate::hash::InternalMap::default();
        stream_fields.insert(crate::vm::FIELD_BUF.to_string(), arr_id);
        stream_fields.insert(crate::vm::FIELD_POS.to_string(), 0);
        stream_fields.insert(crate::vm::FIELD_COUNT.to_string(), len as u32);

        let in_id = vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/io/ByteArrayInputStream;"),
            fields: stream_fields.into(),
        });

        let msg_id = vm.heap.alloc_string("OK");
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(conn_id) {
            fields.insert("connected".to_string(), 1);
            fields.insert("responseCode".to_string(), 200);
            fields.insert("responseMessage".to_string(), msg_id);
            fields.insert("inputStream".to_string(), in_id);
            fields.insert("errorStream".to_string(), 0);
            fields.insert("contentLength".to_string(), len as u32);
            fields.insert("hdrContentLengthSet".to_string(), 1);
            fields.insert("hdrContentLengthLo".to_string(), len as u32);
            fields.insert("hdrContentLengthHi".to_string(), 0);
            fields.insert("statusLine".to_string(), 0);
            fields.insert("hdr_count".to_string(), 0);
        }

        return Ok(());
    }

    if protocol == "http" {
        if field_u32(vm, conn_id, "redirecting") == 0 {
            set_field(vm, conn_id, "redirectCount", 0);
        }

        let host = url.host.clone();
        let port = url.port;
        let query = url.query.clone();
        let actual_port = if port == -1 {
            80
        } else {
            match validate_port(port) {
                Ok(p) => p,
                Err(_) => return Err(format!("java.net.MalformedURLException: Invalid port number: {}", port)),
            }
        };
        let addr_str = format!("{}:{}", host, actual_port);
        let (connect_timeout, read_timeout, method_str, do_output, out_stream_id, chunk_length, fixed_length, follow_redirects) = {
            match vm.heap.get(conn_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let ct = fields.get("connectTimeout").copied().unwrap_or(0);
                    let rt = fields.get("readTimeout").copied().unwrap_or(0);
                    let m_id = fields.get(crate::vm::FIELD_METHOD).copied().unwrap_or(0);
                    let m = vm.heap.get_string(m_id).unwrap_or("GET").to_string();
                    let do_out = fields.get("doOutput").copied().unwrap_or(0) != 0;
                    let out_s = fields.get("outputStream").copied().unwrap_or(0);
                    let chunk = if fields.get("chunkedSet").copied().unwrap_or(0) != 0 {
                        Some(fields.get("chunkLength").copied().unwrap_or(DEFAULT_CHUNK_LENGTH as u32) as i32)
                    } else {
                        None
                    };
                    let fixed = if fields.get("fixedLenSet").copied().unwrap_or(0) != 0 {
                        let lo = fields.get("fixedLenLo").copied().unwrap_or(0) as u64;
                        let hi = fields.get("fixedLenHi").copied().unwrap_or(0) as u64;
                        Some(((hi << 32) | lo) as i64)
                    } else {
                        None
                    };
                    let follow = if fields.get("followRedirectsSet").copied().unwrap_or(0) != 0 {
                        fields.get("followRedirects").copied().unwrap_or(1) != 0
                    } else {
                        FOLLOW_REDIRECTS.load(Ordering::SeqCst)
                    };

                    (ct, rt, m, do_out, out_s, chunk, fixed, follow)
                }
                _ => (0, 0, "GET".to_string(), false, 0, None, None, true),
            }
        };

        let connect_timeout = validate_timeout(connect_timeout as i32)?;
        let read_timeout = validate_timeout(read_timeout as i32)?;
        let mut request_headers: Vec<(String, String)> = Vec::new();
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(conn_id) {
            let hdr_count = fields.get("req_hdr_count").copied().unwrap_or(0);
            if hdr_count > MAX_REQUEST_HEADERS {
                return Err("java.lang.IllegalArgumentException: too many request headers".to_string());
            }

            for i in 0..hdr_count {
                let k_id = fields.get(&format!("req_hdr_k_{}", i)).copied().unwrap_or(0);
                let v_id = fields.get(&format!("req_hdr_v_{}", i)).copied().unwrap_or(0);
                if v_id == 0 {
                    continue;
                }

                let k = vm.heap.get_string(k_id).unwrap_or("").to_string();
                let v = vm.heap.get_string(v_id).unwrap_or("").to_string();
                request_headers.push((k, v));
            }
        }

        let request_path = if path.is_empty() { "/".to_string() } else { path.clone() };
        let full_path = match query {
            Some(q) => format!("{}?{}", request_path, q),
            None => request_path,
        };

        validate_http_request(&method_str, &host, &full_path, &request_headers)?;

        let addrs: Vec<SocketAddr> = addr_str.to_socket_addrs()
            .map_err(|e| format!("java.net.UnknownHostException: {}", e))?
            .collect();

        if addrs.is_empty() {
            return Err(format!("java.net.UnknownHostException: {}", host));
        }

        let mut stream = None;
        let mut last_error = None;
        for addr in &addrs {
            let attempt = if connect_timeout > 0 {
                TcpStream::connect_timeout(addr, Duration::from_millis(connect_timeout as u64))
            } else {
                TcpStream::connect(addr)
            };
            match attempt {
                Ok(connected) => {
                    stream = Some(connected);
                    break;
                }
                Err(e) => last_error = Some(e),
            }
        }

        let mut stream = match stream {
            Some(stream) => stream,
            None => return Err(socket_io_error(&last_error.expect("at least one address was tried"))),
        };

        if read_timeout > 0 {
            stream.set_read_timeout(Some(Duration::from_millis(read_timeout as u64)))
                .map_err(|e| format!("java.net.SocketException: {}", e))?;
        }

        let body_bytes = if do_output && out_stream_id != 0 {
            match vm.heap.get(out_stream_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let buf_id = fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0);
                    let count = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize;

                    match vm.heap.get(buf_id) {
                        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                            to_u8_vec(&b[..count.min(b.len())])
                        }
                        _ => Vec::new(),
                    }
                }
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };

        let (framing_header, framed_body) = frame_http_body(&body_bytes, chunk_length, fixed_length, do_output)?;

        let host_header = if port == -1 || port == 80 {
            host.clone()
        } else {
            format!("{}:{}", host, port)
        };
        let mut req = format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nUser-Agent: DalvikVM/1.0\r\n",
            method_str, full_path, host_header
        );

        if let Some(header) = framing_header {
            req.push_str(&header);
        }

        for (k, v) in &request_headers {
            if k.eq_ignore_ascii_case("content-length") || k.eq_ignore_ascii_case("transfer-encoding") || k.eq_ignore_ascii_case("host") || k.eq_ignore_ascii_case("connection") {
                continue;
            }

            req.push_str(&format!("{}: {}\r\n", k, v));
        }

        req.push_str("\r\n");

        stream.write_all(req.as_bytes()).map_err(|e| socket_io_error(&e))?;

        if !framed_body.is_empty() {
            stream.write_all(&framed_body).map_err(|e| socket_io_error(&e))?;
        }

        stream.flush().map_err(|e| socket_io_error(&e))?;

        let mut resp_raw = Vec::new();
        std::io::Read::by_ref(&mut stream).take(MAX_BUFFERED_RESPONSE_BYTES + 1).read_to_end(&mut resp_raw)
            .map_err(|e| socket_io_error(&e))?;
        if resp_raw.len() as u64 > MAX_BUFFERED_RESPONSE_BYTES {
            return Err("java.io.IOException: response too large to buffer".to_string());
        }

        let response = parse_http_response(&resp_raw, method_str == "HEAD")?;
        if let Some(target) = redirect_target(&url, &method_str, &response, follow_redirects) {
            let hops = field_u32(vm, conn_id, "redirectCount");
            if hops >= MAX_REDIRECTS {
                set_field(vm, conn_id, "redirecting", 0);
                return Err(format!("java.net.ProtocolException: Server redirected too many times ({})", MAX_REDIRECTS));
            }

            if !target.host.eq_ignore_ascii_case(&url.host) {
                strip_request_header(vm, conn_id, "authorization");
            }

            let target_id = alloc_url(vm, &target);
            set_field(vm, conn_id, crate::vm::FIELD_URL, target_id);
            set_field(vm, conn_id, "redirectCount", hops + 1);
            set_field(vm, conn_id, "redirecting", 1);
            let result = execute_connection(vm, conn_id);
            set_field(vm, conn_id, "redirecting", 0);
            return result;
        }

        let code = response.code;
        let msg_id = vm.heap.alloc_string(&response.message);
        let status_line_id = vm.heap.alloc_string(&response.status_line);
        let body_len = response.body.len();
        let body_arr = vm.heap.alloc(DalvikObject::Array {
            element_type: crate::vm::intern_class_name("B"),
            data: ArrayData::Byte(to_i8_vec(&response.body)),
        });

        let mut strm_fields = crate::hash::InternalMap::default();
        strm_fields.insert(crate::vm::FIELD_BUF.to_string(), body_arr);
        strm_fields.insert(crate::vm::FIELD_POS.to_string(), 0);
        strm_fields.insert(crate::vm::FIELD_COUNT.to_string(), body_len as u32);

        let in_id = vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/io/ByteArrayInputStream;"),
            fields: strm_fields.into(),
        });

        let hdr_pairs: Vec<(u32, u32)> = response.headers.iter().map(|(k, v)| {
            (vm.heap.alloc_string(k), vm.heap.alloc_string(v))
        }).collect();

        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(conn_id) {
            fields.insert("connected".to_string(), 1);
            fields.insert("responseCode".to_string(), code as u32);
            fields.insert("responseMessage".to_string(), msg_id);
            fields.insert("statusLine".to_string(), status_line_id);
            fields.insert("contentLength".to_string(), body_len as u32);
            match response.content_length {
                Some(len) => {
                    fields.insert("hdrContentLengthSet".to_string(), 1);
                    fields.insert("hdrContentLengthLo".to_string(), len as u64 as u32);
                    fields.insert("hdrContentLengthHi".to_string(), ((len as u64) >> 32) as u32);
                }
                None => {
                    fields.insert("hdrContentLengthSet".to_string(), 0);
                    fields.insert("hdrContentLengthLo".to_string(), 0);
                    fields.insert("hdrContentLengthHi".to_string(), 0);
                }
            }

            if code < 400 {
                fields.insert("inputStream".to_string(), in_id);
                fields.insert("errorStream".to_string(), 0);
            } else {
                fields.insert("inputStream".to_string(), 0);
                fields.insert("errorStream".to_string(), in_id);
            }

            fields.insert("hdr_count".to_string(), hdr_pairs.len() as u32);
            for (idx, (k_id, v_id)) in hdr_pairs.iter().enumerate() {
                fields.insert(format!("hdr_k_{}", idx), *k_id);
                fields.insert(format!("hdr_v_{}", idx), *v_id);
            }
        }

        return Ok(());
    }

    if protocol == "https" {
        return Err(format!("java.io.IOException: HTTPS not supported without TLS: {}", spec));
    }

    Err(format!("java.io.IOException: Unsupported protocol: {}", protocol))
}

fn java_ip_string(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => v6.segments().iter().map(|seg| format!("{:x}", seg)).collect::<Vec<_>>().join(":"),
    }
}

fn alloc_inet_address(vm: &mut Vm, host: &str, ip: IpAddr) -> u32 {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        IpAddr::V4(_) => ip,
    };
    let host_str_id = if host.is_empty() { 0 } else { vm.heap.alloc_string(host) };
    let ip_str = java_ip_string(ip);
    let ip_str_id = vm.heap.alloc_string(&ip_str);
    let raw_bytes: Vec<i8> = match ip {
        IpAddr::V4(v4) => to_i8_vec(&v4.octets()),
        IpAddr::V6(v6) => to_i8_vec(&v6.octets()),
    };

    let addr_arr_id = vm.heap.alloc(DalvikObject::Array {
        element_type: crate::vm::intern_class_name("B"),
        data: ArrayData::Byte(raw_bytes),
    });

    let mut fields = crate::hash::InternalMap::default();
    fields.insert("hostName".to_string(), host_str_id);
    fields.insert("ip".to_string(), ip_str_id);
    fields.insert("address".to_string(), addr_arr_id);
    fields.insert("family".to_string(), match ip {
        IpAddr::V4(_) => 1,
        IpAddr::V6(_) => 2,
    });

    let class_name = match ip {
        IpAddr::V4(_) => crate::vm::intern_class_name("Ljava/net/Inet4Address;"),
        IpAddr::V6(_) => crate::vm::intern_class_name("Ljava/net/Inet6Address;"),
    };

    vm.heap.alloc(DalvikObject::Instance {
        class_name,
        fields: fields.into(),
    })
}

fn inet_address_ip(vm: &Vm, this_id: u32) -> Option<IpAddr> {
    let (addr_id, ip_id) = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => (fields.get("address").copied().unwrap_or(0), fields.get("ip").copied().unwrap_or(0)),
        _ => return None,
    };

    let octets = match vm.heap.get(addr_id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => to_u8_vec(b),
        _ => Vec::new(),
    };

    match octets.len() {
        4 => Some(IpAddr::V4(Ipv4Addr::new(octets[0], octets[1], octets[2], octets[3]))),
        16 => {
            let mut arr = [0u8; 16];
            arr.copy_from_slice(&octets);
            let v6 = Ipv6Addr::from(arr);
            Some(v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4))
        }
        _ => vm.heap.get_string(ip_id).and_then(|s| s.parse::<IpAddr>().ok()),
    }
}

fn inet_ip(ctx: &NativeCall, this_id: u32) -> Option<IpAddr> {
    inet_address_ip(ctx.vm, this_id)
}

fn endpoint_ip(vm: &Vm, endpoint_id: u32) -> Result<IpAddr, String> {
    let (host_id, addr_id, unresolved) = match vm.heap.get(endpoint_id) {
        Some(DalvikObject::Instance { fields, .. }) => (
            fields.get("host").copied().unwrap_or(0),
            fields.get("addr").copied().unwrap_or(0),
            fields.get("unresolved").copied().unwrap_or(0) != 0,
        ),
        _ => return Err("java.net.SocketException: invalid endpoint".to_string()),
    };

    if unresolved {
        return Err("java.net.SocketException: Unresolved address".to_string());
    }

    if addr_id != 0 {
        return inet_address_ip(vm, addr_id).ok_or_else(|| "java.net.SocketException: invalid bind address".to_string());
    }

    let host = vm.heap.get_string(host_id).unwrap_or("").trim().trim_start_matches('[').trim_end_matches(']').to_string();
    if host.is_empty() || host == "0.0.0.0" {
        return Ok(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    }

    resolve_host(&host)?.into_iter().next().ok_or_else(|| format!("java.net.UnknownHostException: {}", host))
}

fn bind_server_socket(vm: &mut Vm, this_id: u32, ip: IpAddr, port: u16, backlog: i32) -> Result<(), String> {
    if server_socket_closed(vm, this_id) {
        return Err("java.net.SocketException: Socket is closed".to_string());
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {

        if fields.get("bound").copied().unwrap_or(0) != 0 {
            return Err("java.net.BindException: Already bound".to_string());
        }
    }

    let listener = TcpListener::bind((ip, port)).map_err(|e| format!("java.net.BindException: {}", e))?;
    apply_backlog(&listener, backlog)?;
    let local = listener.local_addr().map_err(|e| format!("java.net.SocketException: {}", e))?;
    let handle = next_handle();

    if let Ok(mut map) = LISTENERS.lock() {
        map.insert(handle, (vm_key(vm), Arc::new(Mutex::new(listener))));
    }

    let bind_ip_id = vm.heap.alloc_string(&java_ip_string(local.ip()));
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.insert("handle".to_string(), handle);
        fields.insert("bound".to_string(), 1);
        fields.insert(crate::vm::FIELD_CLOSED.to_string(), 0);
        fields.insert("port".to_string(), local.port() as u32);
        fields.insert("bindIp".to_string(), bind_ip_id);
        if fields.get("soTimeout").is_none() {
            fields.insert("soTimeout".to_string(), 0);
        }
    }

    Ok(())
}

fn parse_ipv4_literal(host: &str) -> Option<Result<Ipv4Addr, ()>> {
    if host.is_empty() || !host.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() > 4 || parts.iter().any(|part| part.is_empty() || part.len() > 10) {
        return Some(Err(()));
    }
    let mut values = Vec::new();
    for part in &parts {
        match part.parse::<u64>() {
            Ok(value) => values.push(value),
            Err(_) => return Some(Err(())),
        }
    }
    let last_limit = 1u64 << (8 * (5 - values.len()));
    if values[..values.len() - 1].iter().any(|&value| value > 255) || values[values.len() - 1] >= last_limit {
        return Some(Err(()));
    }
    let mut octets = [0u8; 4];
    for (i, &value) in values[..values.len() - 1].iter().enumerate() {
        octets[i] = value as u8;
    }
    let last = values[values.len() - 1];
    let tail = 4 - (values.len() - 1);
    for i in 0..tail {
        octets[values.len() - 1 + i] = (last >> (8 * (tail - 1 - i))) as u8;
    }
    Some(Ok(Ipv4Addr::from(octets)))
}

fn resolve_host(host: &str) -> Result<Vec<IpAddr>, String> {
    if host.is_empty() || host == "localhost" {
        return Ok(vec![IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))]);
    }
    if let Some(literal) = parse_ipv4_literal(host) {
        return literal.map(|v4| vec![IpAddr::V4(v4)]).map_err(|_| format!("java.net.UnknownHostException: {}", host));
    }
    let bare = host.split('%').next().unwrap_or(host);
    if let Ok(parsed) = bare.parse::<IpAddr>() {
        if host.contains('%') && !matches!(parsed, IpAddr::V6(v6) if (v6.segments()[0] & 0xffc0) == 0xfe80 || v6.is_multicast()) {
            return Err(format!("java.net.UnknownHostException: {}", host));
        }
        return Ok(vec![parsed]);
    }
    if host.contains(':') {
        return Err(format!("java.net.UnknownHostException: {}", host));
    }
    match format!("{}:0", host).to_socket_addrs() {
        Ok(iter) => {
            let mut ips: Vec<IpAddr> = Vec::new();
            for sa in iter {
                if !ips.contains(&sa.ip()) {
                    ips.push(sa.ip());
                }
            }
            if ips.is_empty() {
                Err(format!("java.net.UnknownHostException: {}", host))
            } else {
                Ok(ips)
            }
        }
        Err(_) => Err(format!("java.net.UnknownHostException: {}", host)),
    }
}

fn inet_check(ip: IpAddr, method: &str) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            match method {
                "isAnyLocalAddress" => v4.is_unspecified(),
                "isLoopbackAddress" => v4.is_loopback(),
                "isLinkLocalAddress" => v4.is_link_local(),
                "isSiteLocalAddress" => v4.is_private(),
                "isMulticastAddress" => v4.is_multicast(),
                "isMCNodeLocal" => false,
                "isMCLinkLocal" => o[0] == 224 && o[1] == 0 && o[2] == 0,
                "isMCSiteLocal" => o[0] == 239 && o[1] == 255,
                "isMCOrgLocal" => o[0] == 239 && (192..=195).contains(&o[1]),
                "isMCGlobal" => v4.is_multicast() && o[0] != 239 && !(o[0] == 224 && o[1] == 0 && o[2] == 0),
                _ => false,
            }
        }
        IpAddr::V6(v6) => {
            let seg = v6.segments();
            let scope = (seg[0] & 0x000f) as u8;
            match method {
                "isAnyLocalAddress" => v6.is_unspecified(),
                "isLoopbackAddress" => v6.is_loopback(),
                "isLinkLocalAddress" => (seg[0] & 0xffc0) == 0xfe80,
                "isSiteLocalAddress" => (seg[0] & 0xffc0) == 0xfec0,
                "isMulticastAddress" => v6.is_multicast(),
                "isMCNodeLocal" => v6.is_multicast() && scope == 1,
                "isMCLinkLocal" => v6.is_multicast() && scope == 2,
                "isMCSiteLocal" => v6.is_multicast() && scope == 5,
                "isMCOrgLocal" => v6.is_multicast() && scope == 8,
                "isMCGlobal" => v6.is_multicast() && scope == 0x0e,
                _ => false,
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
struct ParsedUri {
    scheme: Option<String>,
    authority: Option<String>,
    user_info: Option<String>,
    host: Option<String>,
    port: i32,
    path: Option<String>,
    query: Option<String>,
    fragment: Option<String>,
    opaque: Option<String>,
}

fn uri_error(message: &str, input: &str) -> String {
    format!("java.net.URISyntaxException: {}: {}", message, input)
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&raw[i + 1..i + 3], 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }

        out.push(bytes[i]);
        i += 1;
    }

    String::from_utf8_lossy(&out).into_owned()
}

fn validate_uri_chars(raw: &str) -> Result<(), String> {
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b <= 0x20 || b == 0x7f || b >= 0x80 || matches!(b, b'"' | b'<' | b'>' | b'\\' | b'^' | b'`' | b'{' | b'|' | b'}') {
            return Err(uri_error("Illegal character in URI", raw));
        }

        if b == b'%' {
            if i + 2 >= bytes.len() || !bytes[i + 1].is_ascii_hexdigit() || !bytes[i + 2].is_ascii_hexdigit() {
                return Err(uri_error("Malformed escape pair", raw));
            }

            i += 3;
            continue;
        }

        i += 1;
    }

    Ok(())
}

fn parse_uri_authority(authority: &str, parsed: &mut ParsedUri) {
    parsed.authority = Some(authority.to_string());
    let (user_info, host_port) = match authority.rfind('@') {
        Some(idx) => (Some(authority[..idx].to_string()), &authority[idx + 1..]),
        None => (None, authority),
    };

    let (host, port_str) = if let Some(rest) = host_port.strip_prefix('[') {
        match rest.find(']') {
            Some(close) => {
                let tail = &host_port[close + 2..];
                if tail.is_empty() {
                    (Some(host_port[1..close + 1].to_string()), None)
                } else if let Some(port) = tail.strip_prefix(':') {
                    (Some(host_port[1..close + 1].to_string()), Some(port))
                } else {
                    (None, None)
                }
            }
            None => (None, None),
        }
    } else if let Some(colon) = host_port.rfind(':') {
        (Some(host_port[..colon].to_string()), Some(&host_port[colon + 1..]))
    } else {
        (Some(host_port.to_string()), None)
    };

    let port = match port_str {
        None | Some("") => -1,
        Some(s) if s.bytes().all(|b| b.is_ascii_digit()) => match s.parse::<i64>() {
            Ok(value) if value <= 65535 => value as i32,
            _ => {
                parsed.host = None;
                parsed.user_info = None;
                parsed.port = -1;
                return;
            }
        },
        Some(_) => {
            parsed.host = None;
            parsed.user_info = None;
            parsed.port = -1;
            return;
        }
    };

    let host_ok = match &host {
        Some(h) if h.is_empty() => true,
        Some(h) if h.contains(':') => h.parse::<Ipv6Addr>().is_ok(),
        Some(h) => h.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'%' | b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'=' | b'~')),
        None => false,
    };
    if !host_ok {
        parsed.host = None;
        parsed.user_info = None;
        parsed.port = -1;
        return;
    }

    parsed.user_info = user_info;
    parsed.host = host.map(|h| percent_decode(&h));
    parsed.port = port;
}

fn parse_uri(raw: &str) -> Result<ParsedUri, String> {
    validate_uri_chars(raw)?;
    let mut parsed = ParsedUri { port: -1, ..Default::default() };
    let (rest, fragment) = match raw.find('#') {
        Some(idx) => (&raw[..idx], Some(raw[idx + 1..].to_string())),
        None => (raw, None),
    };
    parsed.fragment = fragment;

    let mut rest = rest;
    if let Some(colon) = rest.find(':') {
        let before = &rest[..colon];
        if !before.contains('/') && !before.contains('?') {
            if !valid_scheme(before) {
                return Err(uri_error("Illegal character in scheme name", raw));
            }

            parsed.scheme = Some(before.to_string());
            rest = &rest[colon + 1..];
            if rest.is_empty() {
                return Err(uri_error("Expected scheme-specific part", raw));
            }

            if !rest.starts_with('/') {
                if rest.contains('[') || rest.contains(']') {
                    return Err(uri_error("Illegal character in opaque part", raw));
                }

                parsed.opaque = Some(rest.to_string());
                return Ok(parsed);
            }
        }
    }

    let (rest_no_query, query) = match rest.find('?') {
        Some(idx) => (&rest[..idx], Some(rest[idx + 1..].to_string())),
        None => (rest, None),
    };
    if query.as_deref().map_or(false, |q| q.contains('[') || q.contains(']'))
        || parsed.fragment.as_deref().map_or(false, |f| f.contains('[') || f.contains(']')) {
        return Err(uri_error("Illegal character in query or fragment", raw));
    }

    parsed.query = query;

    let path = if let Some(after_slashes) = rest_no_query.strip_prefix("//") {
        let (authority, p) = match after_slashes.find('/') {
            Some(idx) => (&after_slashes[..idx], &after_slashes[idx..]),
            None => (after_slashes, ""),
        };
        if authority.contains('[') || authority.contains(']') {
            let host_port = authority.rfind('@').map(|idx| &authority[idx + 1..]).unwrap_or(authority);
            let user_info = authority.rfind('@').map(|idx| &authority[..idx]).unwrap_or("");
            let bracket_ok = !user_info.contains('[') && !user_info.contains(']')
                && host_port.starts_with('[')
                && host_port.matches('[').count() == 1
                && host_port.matches(']').count() == 1
                && host_port.find(']').map_or(false, |close| {
                    let tail = &host_port[close + 1..];
                    tail.is_empty() || tail.strip_prefix(':').map_or(false, |port| port.bytes().all(|b| b.is_ascii_digit()))
                });
            if !bracket_ok {
                return Err(uri_error("Illegal character in authority", raw));
            }
        }

        parse_uri_authority(authority, &mut parsed);
        p
    } else {
        rest_no_query
    };

    if path.contains('[') || path.contains(']') {
        return Err(uri_error("Illegal character in path", raw));
    }

    if parsed.scheme.is_none() && parsed.authority.is_none() {
        let first_segment = path.split('/').next().unwrap_or("");
        if first_segment.contains(':') {
            return Err(uri_error("Relative path in absolute URI", raw));
        }
    }

    parsed.path = Some(path.to_string());
    Ok(parsed)
}

fn quote_uri_component(value: &str, extra_allowed: &[u8]) -> String {
    let mut out = String::new();
    for &b in value.as_bytes() {
        let allowed = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'=' | b':' | b'@') || extra_allowed.contains(&b);
        if allowed {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }

    out
}

fn quote_uri_path(value: &str) -> String {
    quote_uri_component(value, b"/")
}

fn quote_uri_query(value: &str) -> String {
    quote_uri_component(value, b"/?")
}

fn assemble_uri(scheme: Option<&str>, authority: Option<&str>, path: Option<&str>, query: Option<&str>, fragment: Option<&str>) -> Result<String, String> {
    if let Some(scheme) = scheme {
        if !valid_scheme(scheme) {
            return Err(uri_error("Illegal character in scheme name", scheme));
        }
    }

    if let Some(path) = path {
        if scheme.is_some() && !path.is_empty() && !path.starts_with('/') {
            return Err(uri_error("Relative path in absolute URI", path));
        }

        if authority.is_some() && !path.is_empty() && !path.starts_with('/') {
            return Err(uri_error("Relative path in absolute URI", path));
        }

        if authority.is_none() && path.starts_with("//") {
            return Err(uri_error("Illegal character in path", path));
        }
    }

    let mut out = String::new();
    if let Some(scheme) = scheme {
        out.push_str(scheme);
        out.push(':');
    }

    if let Some(authority) = authority {
        out.push_str("//");
        out.push_str(&quote_uri_component(authority, b"[]"));
    }

    if let Some(path) = path {
        out.push_str(&quote_uri_path(path));
    }

    if let Some(query) = query {
        out.push('?');
        out.push_str(&quote_uri_query(query));
    }

    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(&quote_uri_query(fragment));
    }

    parse_uri(&out)?;
    Ok(out)
}

fn uri_string_field(vm: &Vm, this_id: u32) -> String {
    string_field(vm, this_id, "string").unwrap_or_default()
}

fn alloc_uri(vm: &mut Vm, raw: &str) -> u32 {
    let str_id = vm.heap.alloc_string(raw);
    let mut fields = crate::hash::InternalMap::default();
    fields.insert("string".to_string(), str_id);
    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/net/URI;"),
        fields: fields.into(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum TextCharset {
    Utf8,
    Iso88591,
    UsAscii,
    Utf16Be,
    Utf16Le,
    Utf16,
}

fn parse_charset(name: &str) -> Result<TextCharset, String> {
    let squashed: String = name.chars().filter(|c| *c != '-' && *c != '_' && *c != ' ').map(|c| c.to_ascii_uppercase()).collect();
    match squashed.as_str() {
        "UTF8" => Ok(TextCharset::Utf8),
        "ISO88591" | "LATIN1" | "ISO8859" => Ok(TextCharset::Iso88591),
        "USASCII" | "ASCII" | "ANSIX341968" => Ok(TextCharset::UsAscii),
        "UTF16BE" => Ok(TextCharset::Utf16Be),
        "UTF16LE" => Ok(TextCharset::Utf16Le),
        "UTF16" => Ok(TextCharset::Utf16),
        _ => Err(format!("java.io.UnsupportedEncodingException: {}", name)),
    }
}

fn charset_name_arg(ctx: &NativeCall, idx: usize) -> Result<TextCharset, String> {
    let id = ctx.arg(idx);
    if id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    if let Some(name) = ctx.vm.heap.get_string(id) {
        return parse_charset(name);
    }

    let name_id = field_u32(ctx.vm, id, crate::vm::FIELD_NAME);
    match ctx.vm.heap.get_string(name_id) {
        Some(name) => parse_charset(name),
        None => Err("java.lang.NullPointerException".to_string()),
    }
}

fn encode_charset(text: &str, charset: TextCharset) -> Vec<u8> {
    match charset {
        TextCharset::Utf8 => text.as_bytes().to_vec(),
        TextCharset::Iso88591 => text.chars().map(|c| if (c as u32) <= 0xff { c as u8 } else { b'?' }).collect(),
        TextCharset::UsAscii => text.chars().map(|c| if (c as u32) < 0x80 { c as u8 } else { b'?' }).collect(),
        TextCharset::Utf16Be | TextCharset::Utf16Le | TextCharset::Utf16 => {
            let mut out = Vec::new();
            if charset == TextCharset::Utf16 {
                out.extend_from_slice(&[0xfe, 0xff]);
            }

            for unit in text.encode_utf16() {
                if charset == TextCharset::Utf16Le {
                    out.extend_from_slice(&unit.to_le_bytes());
                } else {
                    out.extend_from_slice(&unit.to_be_bytes());
                }
            }

            out
        }
    }
}

fn decode_charset(bytes: &[u8], charset: TextCharset) -> String {
    match charset {
        TextCharset::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        TextCharset::Iso88591 => bytes.iter().map(|&b| b as char).collect(),
        TextCharset::UsAscii => bytes.iter().map(|&b| if b < 0x80 { b as char } else { '\u{fffd}' }).collect(),
        TextCharset::Utf16Be | TextCharset::Utf16Le | TextCharset::Utf16 => {
            let (little_endian, body) = if charset == TextCharset::Utf16Le {
                (true, bytes)
            } else if charset == TextCharset::Utf16 && bytes.starts_with(&[0xff, 0xfe]) {
                (true, &bytes[2..])
            } else if charset == TextCharset::Utf16 && bytes.starts_with(&[0xfe, 0xff]) {
                (false, &bytes[2..])
            } else {
                (false, bytes)
            };
            let mut units: Vec<u16> = body.chunks_exact(2).map(|pair| {
                if little_endian {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                }
            }).collect();
            if body.len() % 2 == 1 {
                units.push(0xfffd);
            }

            String::from_utf16_lossy(&units)
        }
    }
}

fn form_encode(text: &str, charset: TextCharset) -> String {
    let mut out = String::new();
    for byte in encode_charset(text, charset) {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => out.push(byte as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", byte)),
        }
    }

    out
}

fn form_decode(text: &str, charset: TextCharset) -> Result<String, String> {
    let raw = text.as_bytes();
    let mut bytes = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        match raw[i] {
            b'+' => {
                bytes.push(b' ');
                i += 1;
            }
            b'%' => {
                if i + 2 >= raw.len() || !raw[i + 1].is_ascii_hexdigit() || !raw[i + 2].is_ascii_hexdigit() {
                    return Err(format!("java.lang.IllegalArgumentException: URLDecoder: Illegal hex characters in escape (%) pattern - {}", &text[i..]));
                }

                bytes.push(u8::from_str_radix(&text[i + 1..i + 3], 16).expect("hex digits were checked"));
                i += 3;
            }
            _ => {
                let ch = text[i..].chars().next().expect("index is inside the string");
                bytes.extend_from_slice(&encode_charset(&ch.to_string(), charset));
                i += ch.len_utf8();
            }
        }
    }

    Ok(decode_charset(&bytes, charset))
}

fn alloc_inet_socket_address(vm: &mut Vm, host_id: u32, addr_id: u32, port: i32, unresolved: bool) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    fields.insert("host".to_string(), host_id);
    fields.insert("port".to_string(), port as u32);
    fields.insert("addr".to_string(), addr_id);
    fields.insert("unresolved".to_string(), if unresolved { 1 } else { 0 });
    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/net/InetSocketAddress;"),
        fields: fields.into(),
    })
}

fn is_ip_literal(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.parse::<IpAddr>().is_ok() || matches!(parse_ipv4_literal(bare), Some(Ok(_)))
}

fn socket_closed(vm: &Vm, this_id: u32) -> bool {
    if field_u32(vm, this_id, crate::vm::FIELD_CLOSED) != 0 {
        return true;
    }

    let handle = field_u32(vm, this_id, "handle");
    let was_open = field_u32(vm, this_id, "connected") != 0 || field_u32(vm, this_id, "bound") != 0;
    was_open && handle != 0 && lookup_socket(vm, handle).is_none()
}

fn server_socket_closed(vm: &Vm, this_id: u32) -> bool {
    if field_u32(vm, this_id, crate::vm::FIELD_CLOSED) != 0 {
        return true;
    }

    let handle = field_u32(vm, this_id, "handle");
    field_u32(vm, this_id, "bound") != 0 && handle != 0 && lookup_listener(vm, handle).is_none()
}

fn apply_socket_options(stream: &TcpStream, so_timeout: u32, tcp_no_delay: bool) -> Result<(), String> {
    let duration = if so_timeout > 0 { Some(Duration::from_millis(so_timeout as u64)) } else { None };
    stream.set_read_timeout(duration).map_err(|e| format!("java.net.SocketException: {}", e))?;
    stream.set_nodelay(tcp_no_delay).map_err(|e| format!("java.net.SocketException: {}", e))
}

fn connect_tcp(addrs: &[SocketAddr], timeout_ms: u32) -> Result<TcpStream, String> {
    let mut last_error = None;
    for addr in addrs {
        let attempt = if timeout_ms > 0 {
            TcpStream::connect_timeout(addr, Duration::from_millis(timeout_ms as u64))
        } else {
            TcpStream::connect(addr)
        };
        match attempt {
            Ok(stream) => return Ok(stream),
            Err(e) => last_error = Some(e),
        }
    }

    Err(socket_io_error(&last_error.expect("at least one address was tried")))
}

fn store_connected_socket(vm: &mut Vm, this_id: u32, stream: TcpStream, remote_port: u16) -> Result<(), String> {
    let so_timeout = field_u32(vm, this_id, "soTimeout");
    let tcp_no_delay = field_u32(vm, this_id, "tcpNoDelay") != 0;
    apply_socket_options(&stream, so_timeout, tcp_no_delay)?;
    let local_port = stream.local_addr().map(|a| a.port()).unwrap_or(0);
    let local_ip = stream.local_addr().map(|a| java_ip_string(a.ip())).unwrap_or_default();
    let remote_ip = stream.peer_addr().map(|a| java_ip_string(a.ip())).unwrap_or_default();
    let handle = next_handle();

    if let Ok(mut map) = SOCKETS.lock() {
        map.insert(handle, (vm_key(vm), Arc::new(Mutex::new(stream))));
    }

    let local_ip_id = vm.heap.alloc_string(&local_ip);
    let remote_ip_id = vm.heap.alloc_string(&remote_ip);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.insert("handle".to_string(), handle);
        fields.insert("connected".to_string(), 1);
        fields.insert("bound".to_string(), 1);
        fields.insert(crate::vm::FIELD_CLOSED.to_string(), 0);
        fields.insert("port".to_string(), remote_port as u32);
        fields.insert("localPort".to_string(), local_port as u32);
        fields.insert("localIp".to_string(), local_ip_id);
        fields.insert("remoteIp".to_string(), remote_ip_id);
    }

    Ok(())
}

fn close_socket_object(vm: &mut Vm, this_id: u32) {
    let handle = field_u32(vm, this_id, "handle");
    let input_id = field_u32(vm, this_id, "inputStream");
    let output_id = field_u32(vm, this_id, "outputStream");
    close_socket_handle_for(vm, handle);
    set_field(vm, this_id, crate::vm::FIELD_CLOSED, 1);
    if input_id != 0 {
        set_field(vm, input_id, crate::vm::FIELD_CLOSED, 1);
    }

    if output_id != 0 {
        set_field(vm, output_id, crate::vm::FIELD_CLOSED, 1);
    }
}

pub fn invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let clean = crate::native::common::clean_class_name(ctx.class);
    match (clean, ctx.method) {
        ("java/net/InetAddress", "getByName")
        | ("java/net/Inet4Address", "getByName")
        | ("java/net/Inet6Address", "getByName") => {
            let host = if ctx.arg(0) == 0 { String::new() } else { ctx.string_arg(0) };
            let ip = match resolve_host(&host) {
                Ok(ips) => ips[0],
                Err(e) => return Some(Err(e)),
            };
            let name = if host.is_empty() { "localhost" } else { &host };
            let id = alloc_inet_address(ctx.vm, name, ip);
            Some(ctx.ok_val(id as u64))
        }

        ("java/net/InetAddress", "getAllByName")
        | ("java/net/Inet4Address", "getAllByName")
        | ("java/net/Inet6Address", "getAllByName") => {
            let host = if ctx.arg(0) == 0 { String::new() } else { ctx.string_arg(0) };
            let ips = match resolve_host(&host) {
                Ok(ips) => ips,
                Err(e) => return Some(Err(e)),
            };
            let name = if host.is_empty() { "localhost" } else { &host };
            let ids: Vec<u32> = ips.iter().map(|&ip| alloc_inet_address(ctx.vm, name, ip)).collect();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/net/InetAddress;"),
                data: ArrayData::Object(ids),
            });

            Some(ctx.ok_val(arr_id as u64))
        }

        ("java/net/InetAddress", "getByAddress")
        | ("java/net/Inet4Address", "getByAddress")
        | ("java/net/Inet6Address", "getByAddress") => {
            let (host, addr_id) = if ctx.args.len() > 1 {
                (ctx.string_arg(0), ctx.arg(1))
            } else {
                ("".to_string(), ctx.arg(0))
            };

            let octets = match ctx.vm.heap.get(addr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => to_u8_vec(b),
                _ => return Some(Err("java.net.UnknownHostException: addr is of illegal length".to_string())),
            };

            let ip = if octets.len() == 4 {
                IpAddr::V4(Ipv4Addr::new(octets[0], octets[1], octets[2], octets[3]))
            } else if octets.len() == 16 {
                let mut arr = [0u8; 16];
                arr.copy_from_slice(&octets);
                IpAddr::V6(Ipv6Addr::from(arr))
            } else {
                return Some(Err("java.net.UnknownHostException: addr is of illegal length".to_string()));
            };

            let h = host;
            let id = alloc_inet_address(ctx.vm, &h, ip);
            Some(ctx.ok_val(id as u64))
        }

        ("java/net/InetAddress", "getLoopbackAddress")
        | ("java/net/Inet4Address", "getLoopbackAddress")
        | ("java/net/Inet6Address", "getLoopbackAddress") => {
            let id = alloc_inet_address(ctx.vm, "localhost", IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)));
            Some(ctx.ok_val(id as u64))
        }

        ("java/net/InetAddress", "getLocalHost")
        | ("java/net/Inet4Address", "getLocalHost")
        | ("java/net/Inet6Address", "getLocalHost") => {
            let hostname = std::env::var("HOSTNAME").ok().map(|h| h.trim().to_string()).filter(|h| !h.is_empty())
                .or_else(|| std::fs::read_to_string("/etc/hostname").ok().map(|h| h.trim().to_string()).filter(|h| !h.is_empty()));
            let hostname = match hostname {
                Some(hostname) => hostname,
                None => return Some(Err("java.net.UnknownHostException: local host name could not be determined".to_string())),
            };
            let ip = match resolve_host(&hostname) {
                Ok(ips) => ips[0],
                Err(e) => return Some(Err(e)),
            };
            let id = alloc_inet_address(ctx.vm, &hostname, ip);
            Some(ctx.ok_val(id as u64))
        }

        ("java/net/InetAddress", "getHostAddress")
        | ("java/net/Inet4Address", "getHostAddress")
        | ("java/net/Inet6Address", "getHostAddress") => {
            let this_id = ctx.this();
            match inet_ip(ctx, this_id) {
                Some(ip) => {
                    let id = ctx.vm.heap.alloc_string(&java_ip_string(ip));
                    Some(ctx.ok_val(id as u64))
                }
                None => Some(ctx.ok_val(0)),
            }
        }

        ("java/net/InetAddress", "getHostName")
        | ("java/net/InetAddress", "getCanonicalHostName")
        | ("java/net/Inet4Address", "getHostName")
        | ("java/net/Inet6Address", "getHostName")
        | ("java/net/Inet4Address", "getCanonicalHostName")
        | ("java/net/Inet6Address", "getCanonicalHostName") => {
            let this_id = ctx.this();
            let host_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("hostName").copied().unwrap_or(0),
                _ => 0,
            };
            if host_id != 0 {
                return Some(ctx.ok_val(host_id as u64));
            }
            match inet_ip(ctx, this_id) {
                Some(ip) => {
                    let id = ctx.vm.heap.alloc_string(&java_ip_string(ip));
                    Some(ctx.ok_val(id as u64))
                }
                None => Some(ctx.ok_val(0)),
            }
        }

        ("java/net/InetAddress", "getAddress")
        | ("java/net/Inet4Address", "getAddress")
        | ("java/net/Inet6Address", "getAddress") => {
            let this_id = ctx.this();
            let addr_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("address").copied().unwrap_or(0),
                _ => 0,
            };
            let copy_id = match ctx.vm.heap.get(addr_id) {
                Some(DalvikObject::Array { element_type, data: ArrayData::Byte(b) }) => {
                    let element_type = *element_type;
                    let bytes = b.clone();
                    ctx.vm.heap.alloc(DalvikObject::Array { element_type, data: ArrayData::Byte(bytes) })
                }
                _ => addr_id,
            };

            Some(ctx.ok_val(copy_id as u64))
        }

        ("java/net/InetAddress", "isAnyLocalAddress")
        | ("java/net/Inet4Address", "isAnyLocalAddress")
        | ("java/net/Inet6Address", "isAnyLocalAddress")
        | ("java/net/InetAddress", "isLoopbackAddress")
        | ("java/net/Inet4Address", "isLoopbackAddress")
        | ("java/net/Inet6Address", "isLoopbackAddress")
        | ("java/net/InetAddress", "isLinkLocalAddress")
        | ("java/net/Inet4Address", "isLinkLocalAddress")
        | ("java/net/Inet6Address", "isLinkLocalAddress")
        | ("java/net/InetAddress", "isSiteLocalAddress")
        | ("java/net/Inet4Address", "isSiteLocalAddress")
        | ("java/net/Inet6Address", "isSiteLocalAddress")
        | ("java/net/InetAddress", "isMulticastAddress")
        | ("java/net/Inet4Address", "isMulticastAddress")
        | ("java/net/Inet6Address", "isMulticastAddress")
        | ("java/net/InetAddress", "isMCNodeLocal")
        | ("java/net/Inet4Address", "isMCNodeLocal")
        | ("java/net/Inet6Address", "isMCNodeLocal")
        | ("java/net/InetAddress", "isMCLinkLocal")
        | ("java/net/Inet4Address", "isMCLinkLocal")
        | ("java/net/Inet6Address", "isMCLinkLocal")
        | ("java/net/InetAddress", "isMCSiteLocal")
        | ("java/net/Inet4Address", "isMCSiteLocal")
        | ("java/net/Inet6Address", "isMCSiteLocal")
        | ("java/net/InetAddress", "isMCOrgLocal")
        | ("java/net/Inet4Address", "isMCOrgLocal")
        | ("java/net/Inet6Address", "isMCOrgLocal")
        | ("java/net/InetAddress", "isMCGlobal")
        | ("java/net/Inet4Address", "isMCGlobal")
        | ("java/net/Inet6Address", "isMCGlobal") => {
            let this_id = ctx.this();
            let result = match inet_ip(ctx, this_id) {
                Some(ip) => inet_check(ip, ctx.method),
                None => matches!(ctx.method, "isAnyLocalAddress" | "isLoopbackAddress" | "isLinkLocalAddress" | "isSiteLocalAddress"),
            };
            Some(ctx.ok_bool(result))
        }

        ("java/net/InetAddress", crate::vm::METHOD_TO_STRING)
        | ("java/net/Inet4Address", crate::vm::METHOD_TO_STRING)
        | ("java/net/Inet6Address", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let h = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let h_id = fields.get("hostName").copied().unwrap_or(0);
                    ctx.vm.heap.get_string(h_id).unwrap_or("").to_string()
                }
                _ => String::new(),
            };
            let ip = inet_ip(ctx, this_id).map_or(String::new(), java_ip_string);
            let text = format!("{}/{}", h, ip);
            let id = ctx.vm.heap.alloc_string(&text);
            Some(ctx.ok_val(id as u64))
        }

        ("java/net/InetAddress", crate::vm::METHOD_EQUALS)
        | ("java/net/Inet4Address", crate::vm::METHOD_EQUALS)
        | ("java/net/Inet6Address", crate::vm::METHOD_EQUALS) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if this_id == other_id {
                return Some(ctx.ok_bool(true));
            }
            if other_id == 0 {
                return Some(ctx.ok_bool(false));
            }
            let other_is_inet = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Instance { class_name, .. }) => matches!(&**class_name, "Ljava/net/InetAddress;" | "Ljava/net/Inet4Address;" | "Ljava/net/Inet6Address;"),
                _ => false,
            };
            if !other_is_inet {
                return Some(ctx.ok_bool(false));
            }
            let ip1 = inet_ip(ctx, this_id);
            let ip2 = inet_ip(ctx, other_id);
            Some(ctx.ok_bool(ip1.is_some() && ip1 == ip2))
        }

        ("java/net/InetAddress", crate::vm::METHOD_HASH_CODE)
        | ("java/net/Inet4Address", crate::vm::METHOD_HASH_CODE)
        | ("java/net/Inet6Address", crate::vm::METHOD_HASH_CODE) => {
            let this_id = ctx.this();
            let h = match inet_ip(ctx, this_id) {
                Some(IpAddr::V4(v4)) => u32::from(v4),
                Some(IpAddr::V6(v6)) => v6.octets().chunks(4).fold(0u32, |acc, chunk| {
                    acc.wrapping_add(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
                }),
                None => 0,
            };
            Some(ctx.ok_val(h as u64))
        }

        ("java/net/Inet6Address", "isIPv4CompatibleAddress") => {
            let this_id = ctx.this();
            let result = match inet_ip(ctx, this_id) {
                Some(IpAddr::V6(v6)) => {
                    let o = v6.octets();
                    o[..12].iter().all(|&b| b == 0) && !v6.is_unspecified() && !v6.is_loopback()
                }
                _ => false,
            };
            Some(ctx.ok_bool(result))
        }

        ("java/net/Inet6Address", "getScopeId") => Some(ctx.ok_val(0)),

        ("java/net/InetSocketAddress", "<init>") => {
            let this_id = ctx.this();
            let port = if ctx.args.len() == 2 {
                ctx.arg_i32(1)
            } else if ctx.args.len() >= 3 {
                ctx.arg_i32(2)
            } else {
                0
            };
            if let Err(e) = validate_port(port) {
                return Some(Err(e));
            }

            let (host_id, addr_id, unresolved) = if ctx.args.len() == 2 {
                let addr_id = alloc_inet_address(ctx.vm, "", IpAddr::V4(Ipv4Addr::UNSPECIFIED));
                (0, addr_id, false)
            } else if ctx.args.len() >= 3 {
                let first_arg = ctx.arg(1);
                let inet_arg = matches!(ctx.vm.heap.get(first_arg), Some(DalvikObject::Instance { class_name, .. }) if class_name.contains("InetAddress"));
                let sig_is_inet = ctx.sig.map_or(false, |sig| sig.starts_with("(Ljava/net/InetAddress;"));
                if inet_arg || sig_is_inet {
                    let addr_id = if first_arg == 0 {
                        alloc_inet_address(ctx.vm, "", IpAddr::V4(Ipv4Addr::UNSPECIFIED))
                    } else {
                        first_arg
                    };
                    (0, addr_id, false)
                } else {
                    if first_arg == 0 {
                        return Some(Err("java.lang.IllegalArgumentException: hostname can't be null".to_string()));
                    }

                    let hostname = ctx.string_arg(1);
                    match resolve_host(hostname.trim().trim_start_matches('[').trim_end_matches(']')) {
                        Ok(ips) => {
                            let addr_host = if is_ip_literal(&hostname) { "" } else { hostname.as_str() };
                            let addr_id = alloc_inet_address(ctx.vm, addr_host, ips[0]);
                            (first_arg, addr_id, false)
                        }
                        Err(_) => (first_arg, 0, true),
                    }
                }
            } else {
                let addr_id = alloc_inet_address(ctx.vm, "", IpAddr::V4(Ipv4Addr::UNSPECIFIED));
                (0, addr_id, false)
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("host".to_string(), host_id);
                fields.insert("port".to_string(), port as u32);
                fields.insert("addr".to_string(), addr_id);
                fields.insert("unresolved".to_string(), if unresolved { 1 } else { 0 });
            }

            Some(ctx.ok_void())
        }

        ("java/net/InetSocketAddress", "createUnresolved") => {
            if ctx.arg(0) == 0 {
                return Some(Err("java.lang.IllegalArgumentException: hostname can't be null".to_string()));
            }

            let port = ctx.arg_i32(1);
            if let Err(e) = validate_port(port) {
                return Some(Err(e));
            }

            let id = alloc_inet_socket_address(ctx.vm, ctx.arg(0), 0, port, true);
            Some(ctx.ok_val(id as u64))
        }

        ("java/net/InetSocketAddress", "getPort") | ("java/net/Socket", "getPort") => {
            let this_id = ctx.this();
            let pt = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("port").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(pt as u64))
        }

        ("java/net/InetSocketAddress", "getHostName") => {
            let this_id = ctx.this();
            let host_id = field_u32(ctx.vm, this_id, "host");
            if host_id != 0 {
                return Some(ctx.ok_val(host_id as u64));
            }

            let addr_id = field_u32(ctx.vm, this_id, "addr");
            let name_id = field_u32(ctx.vm, addr_id, "hostName");
            if name_id != 0 {
                return Some(ctx.ok_val(name_id as u64));
            }

            let ip_id = field_u32(ctx.vm, addr_id, "ip");
            Some(ctx.ok_val(ip_id as u64))
        }

        ("java/net/InetSocketAddress", "getHostString") => {
            let this_id = ctx.this();
            let host_id = field_u32(ctx.vm, this_id, "host");
            if host_id != 0 {
                return Some(ctx.ok_val(host_id as u64));
            }

            let addr_id = field_u32(ctx.vm, this_id, "addr");
            let ip_id = field_u32(ctx.vm, addr_id, "ip");
            Some(ctx.ok_val(ip_id as u64))
        }

        ("java/net/InetSocketAddress", "getAddress") => {
            let this_id = ctx.this();
            let addr_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("addr").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(addr_id as u64))
        }
        ("java/net/InetSocketAddress", "isUnresolved") => {
            let this_id = ctx.this();
            let unresolved = field_u32(ctx.vm, this_id, "unresolved") != 0
                || (field_u32(ctx.vm, this_id, "addr") == 0 && field_u32(ctx.vm, this_id, "host") != 0);
            Some(ctx.ok_bool(unresolved))
        }

        ("java/net/InetSocketAddress", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let port = field_u32(ctx.vm, this_id, "port") as i32;
            let host = string_field(ctx.vm, this_id, "host");
            let addr_id = field_u32(ctx.vm, this_id, "addr");
            let text = if let Some(hostname) = host {
                if addr_id == 0 {
                    format!("{}/<unresolved>:{}", hostname, port)
                } else {
                    let ip = string_field(ctx.vm, addr_id, "ip").unwrap_or_default();
                    format!("{}/{}:{}", hostname, ip, port)
                }
            } else if addr_id != 0 {
                let addr_host = string_field(ctx.vm, addr_id, "hostName").unwrap_or_default();
                let ip = string_field(ctx.vm, addr_id, "ip").unwrap_or_default();
                format!("{}/{}:{}", addr_host, ip, port)
            } else {
                format!("<unresolved>:{}", port)
            };
            let sid = ctx.vm.heap.alloc_string(&text);
            Some(ctx.ok_val(sid as u64))
        }

        ("java/net/InetSocketAddress", crate::vm::METHOD_EQUALS) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if this_id == other_id {
                return Some(ctx.ok_bool(true));
            }

            let other_is_address = matches!(ctx.vm.heap.get(other_id), Some(DalvikObject::Instance { class_name, .. }) if class_name.contains("InetSocketAddress"));
            if !other_is_address || field_u32(ctx.vm, this_id, "port") != field_u32(ctx.vm, other_id, "port") {
                return Some(ctx.ok_bool(false));
            }

            let this_addr = field_u32(ctx.vm, this_id, "addr");
            let other_addr = field_u32(ctx.vm, other_id, "addr");
            let equal = if this_addr != 0 && other_addr != 0 {
                inet_address_ip(ctx.vm, this_addr) == inet_address_ip(ctx.vm, other_addr)
            } else if this_addr == 0 && other_addr == 0 {
                let this_host = string_field(ctx.vm, this_id, "host").unwrap_or_default();
                let other_host = string_field(ctx.vm, other_id, "host").unwrap_or_default();
                this_host.eq_ignore_ascii_case(&other_host)
            } else {
                false
            };
            Some(ctx.ok_bool(equal))
        }

        ("java/net/InetSocketAddress", crate::vm::METHOD_HASH_CODE) => {
            let this_id = ctx.this();
            let port = field_u32(ctx.vm, this_id, "port") as i32;
            let addr_id = field_u32(ctx.vm, this_id, "addr");
            let base = if addr_id != 0 {
                match inet_address_ip(ctx.vm, addr_id) {
                    Some(IpAddr::V4(v4)) => u32::from(v4) as i32,
                    Some(IpAddr::V6(v6)) => v6.octets().chunks(4).fold(0i32, |acc, chunk| {
                        acc.wrapping_add(i32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
                    }),
                    None => 0,
                }
            } else {
                string_field(ctx.vm, this_id, "host").unwrap_or_default().to_ascii_lowercase().chars()
                    .fold(0i32, |acc, c| acc.wrapping_mul(31).wrapping_add(c as i32))
            };
            Some(ctx.ok_val(base.wrapping_add(port) as u32 as u64))
        }

        ("java/net/URI", "<init>") => {
            let this_id = ctx.this();
            let opt_string = |ctx: &NativeCall, idx: usize| -> Option<String> {
                if ctx.arg(idx) == 0 {
                    None
                } else {
                    Some(ctx.string_arg(idx))
                }
            };
            let assembled = if ctx.args.len() == 2 {
                if ctx.arg(1) == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                let raw = ctx.string_arg(1);
                match parse_uri(&raw) {
                    Ok(_) => raw,
                    Err(e) => return Some(Err(e)),
                }
            } else if ctx.args.len() == 4 {
                let scheme = opt_string(ctx, 1);
                if ctx.arg(2) == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                let ssp = ctx.string_arg(2);
                let fragment = opt_string(ctx, 3);
                if let Some(scheme) = &scheme {
                    if !valid_scheme(scheme) {
                        return Some(Err(uri_error("Illegal character in scheme name", scheme)));
                    }
                }

                let mut out = String::new();
                if let Some(scheme) = &scheme {
                    out.push_str(scheme);
                    out.push(':');
                }

                out.push_str(&quote_uri_component(&ssp, b"/?"));
                if let Some(fragment) = &fragment {
                    out.push('#');
                    out.push_str(&quote_uri_query(fragment));
                }

                match parse_uri(&out) {
                    Ok(_) => out,
                    Err(e) => return Some(Err(e)),
                }
            } else if ctx.args.len() == 6 {
                let scheme = opt_string(ctx, 1);
                let authority = opt_string(ctx, 2);
                let path = opt_string(ctx, 3);
                let query = opt_string(ctx, 4);
                let fragment = opt_string(ctx, 5);
                match assemble_uri(scheme.as_deref(), authority.as_deref(), path.as_deref(), query.as_deref(), fragment.as_deref()) {
                    Ok(out) => out,
                    Err(e) => return Some(Err(e)),
                }
            } else if ctx.args.len() >= 8 {
                let scheme = opt_string(ctx, 1);
                let user_info = opt_string(ctx, 2);
                let host = opt_string(ctx, 3);
                let port = ctx.arg_i32(4);
                let path = opt_string(ctx, 5);
                let query = opt_string(ctx, 6);
                let fragment = opt_string(ctx, 7);
                if port < -1 {
                    return Some(Err(uri_error("Invalid port number", &port.to_string())));
                }

                let authority = match &host {
                    Some(host) => {
                        let mut authority = String::new();
                        if let Some(user_info) = &user_info {
                            authority.push_str(user_info);
                            authority.push('@');
                        }

                        if host.contains(':') && !host.starts_with('[') {
                            authority.push('[');
                            authority.push_str(host);
                            authority.push(']');
                        } else {
                            authority.push_str(host);
                        }

                        if port != -1 {
                            authority.push(':');
                            authority.push_str(&port.to_string());
                        }

                        Some(authority)
                    }
                    None => {
                        if user_info.is_some() || port != -1 {
                            return Some(Err(uri_error("Authority expected", "")));
                        }

                        None
                    }
                };
                match assemble_uri(scheme.as_deref(), authority.as_deref(), path.as_deref(), query.as_deref(), fragment.as_deref()) {
                    Ok(out) => out,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                return Some(Err("java.lang.NullPointerException".to_string()));
            };

            let str_id = ctx.vm.heap.alloc_string(&assembled);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("string".to_string(), str_id);
            }

            Some(ctx.ok_void())
        }

        ("java/net/URI", "create") => {
            let str_id = ctx.arg(0);
            if str_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let raw = ctx.string_arg(0);
            if let Err(e) = parse_uri(&raw) {
                return Some(Err(format!("java.lang.IllegalArgumentException: {}", e)));
            }

            let uid = alloc_uri(ctx.vm, &raw);
            Some(ctx.ok_val(uid as u64))
        }

        ("java/net/URI", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let sid = fields.get("string").copied().unwrap_or(0);
                return Some(ctx.ok_val(sid as u64));
            }

            Some(ctx.ok_val(0))
        }

        ("java/net/URI", "getPath") => {
            let raw = uri_string_field(ctx.vm, ctx.this());
            match parse_uri(&raw).ok().and_then(|parsed| parsed.path) {
                Some(path) => {
                    let id = ctx.vm.heap.alloc_string(&percent_decode(&path));
                    Some(ctx.ok_val(id as u64))
                }
                None => Some(ctx.ok_val(0)),
            }
        }

        ("java/net/URI", "getScheme") => {
            let raw = uri_string_field(ctx.vm, ctx.this());
            match parse_uri(&raw).ok().and_then(|parsed| parsed.scheme) {
                Some(scheme) => {
                    let id = ctx.vm.heap.alloc_string(&scheme);
                    Some(ctx.ok_val(id as u64))
                }
                None => Some(ctx.ok_val(0)),
            }
        }

        ("java/net/URI", "getHost") => {
            let raw = uri_string_field(ctx.vm, ctx.this());
            match parse_uri(&raw).ok().and_then(|parsed| parsed.host) {
                Some(host) => {
                    let id = ctx.vm.heap.alloc_string(&host);
                    Some(ctx.ok_val(id as u64))
                }
                None => Some(ctx.ok_val(0)),
            }
        }

        ("java/net/URI", "getPort") => {
            let raw = uri_string_field(ctx.vm, ctx.this());
            let port = parse_uri(&raw).map(|parsed| parsed.port).unwrap_or(-1);
            Some(ctx.ok_val(port as u32 as u64))
        }

        ("java/net/URI", "getQuery") => {
            let raw = uri_string_field(ctx.vm, ctx.this());
            match parse_uri(&raw).ok().and_then(|parsed| parsed.query) {
                Some(query) => {
                    let id = ctx.vm.heap.alloc_string(&percent_decode(&query));
                    Some(ctx.ok_val(id as u64))
                }
                None => Some(ctx.ok_val(0)),
            }
        }

        ("java/net/URI", "getAuthority")
        | ("java/net/URI", "getRawAuthority")
        | ("java/net/URI", "getUserInfo")
        | ("java/net/URI", "getRawUserInfo")
        | ("java/net/URI", "getRawPath")
        | ("java/net/URI", "getRawQuery")
        | ("java/net/URI", "getFragment")
        | ("java/net/URI", "getRawFragment")
        | ("java/net/URI", "getSchemeSpecificPart")
        | ("java/net/URI", "getRawSchemeSpecificPart")
        | ("java/net/URI", "isAbsolute")
        | ("java/net/URI", "isOpaque") => {
            let raw = uri_string_field(ctx.vm, ctx.this());
            let parsed = parse_uri(&raw).unwrap_or_default();
            if ctx.method == "isAbsolute" {
                return Some(ctx.ok_bool(parsed.scheme.is_some()));
            }

            if ctx.method == "isOpaque" {
                return Some(ctx.ok_bool(parsed.opaque.is_some()));
            }

            let raw_ssp = {
                let without_fragment = raw.split('#').next().unwrap_or("");
                match &parsed.scheme {
                    Some(scheme) => without_fragment[scheme.len() + 1..].to_string(),
                    None => without_fragment.to_string(),
                }
            };
            let value = match ctx.method {
                "getAuthority" => parsed.authority.map(|value| percent_decode(&value)),
                "getRawAuthority" => parsed.authority,
                "getUserInfo" => parsed.user_info.map(|value| percent_decode(&value)),
                "getRawUserInfo" => parsed.user_info,
                "getRawPath" => parsed.path,
                "getRawQuery" => parsed.query,
                "getFragment" => parsed.fragment.map(|value| percent_decode(&value)),
                "getRawFragment" => parsed.fragment,
                "getSchemeSpecificPart" => Some(percent_decode(&raw_ssp)),
                "getRawSchemeSpecificPart" => Some(raw_ssp),
                _ => None,
            };
            match value {
                Some(value) => {
                    let id = ctx.vm.heap.alloc_string(&value);
                    Some(ctx.ok_val(id as u64))
                }
                None => Some(ctx.ok_val(0)),
            }
        }

        ("java/net/URI", "toURL") => {
            let spec = uri_string_field(ctx.vm, ctx.this());
            let uri = match parse_uri(&spec) {
                Ok(uri) => uri,
                Err(e) => return Some(Err(e)),
            };
            if uri.scheme.is_none() {
                return Some(Err("java.lang.IllegalArgumentException: URI is not absolute".to_string()));
            }

            let parsed = match parse_url(&spec) {
                Ok(p) => p,
                Err(e) => return Some(Err(e)),
            };
            let url_id = alloc_url(ctx.vm, &parsed);
            Some(ctx.ok_val(url_id as u64))
        }

        ("java/net/URL", "<init>") => {
            let this_id = ctx.this();
            let first_is_url = matches!(ctx.vm.heap.get(ctx.arg(1)), Some(DalvikObject::Instance { class_name, .. }) if class_name.contains("java/net/URL"));
            let parsed = if ctx.args.len() == 2 {
                if ctx.arg(1) == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                match parse_url(&ctx.string_arg(1)) {
                    Ok(parsed) => parsed,
                    Err(e) => return Some(Err(e)),
                }
            } else if ctx.args.len() == 3 || (ctx.args.len() == 4 && (first_is_url || ctx.arg(1) == 0 && ctx.sig.map_or(false, |sig| sig.starts_with("(Ljava/net/URL;")))) {
                if ctx.arg(2) == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                let spec = ctx.string_arg(2);
                if ctx.arg(1) == 0 {
                    match parse_url(&spec) {
                        Ok(parsed) => parsed,
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    let context = match url_fields(ctx.vm, ctx.arg(1)) {
                        Some(context) if !context.protocol.is_empty() => context,
                        _ => return Some(Err("java.net.MalformedURLException: no protocol".to_string())),
                    };
                    match resolve_url(&context, &spec) {
                        Ok(parsed) => parsed,
                        Err(e) => return Some(Err(e)),
                    }
                }
            } else if ctx.args.len() >= 4 {
                if ctx.arg(1) == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                let protocol = ctx.string_arg(1).to_ascii_lowercase();
                if !valid_scheme(&protocol) || !is_known_protocol(&protocol) {
                    return Some(Err(format!("java.net.MalformedURLException: unknown protocol: {}", protocol)));
                }

                let host = if ctx.arg(2) == 0 { String::new() } else { ctx.string_arg(2) };
                let (port, file) = if ctx.args.len() >= 5 {
                    if ctx.arg(4) == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }

                    (ctx.arg_i32(3), ctx.string_arg(4))
                } else {
                    if ctx.arg(3) == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }

                    (-1, ctx.string_arg(3))
                };
                let port = match validate_url_port(port) {
                    Ok(port) => port,
                    Err(e) => return Some(Err(e)),
                };
                let authority_host = if host.contains(':') && !host.starts_with('[') {
                    format!("[{}]", host)
                } else {
                    host.clone()
                };
                let authority = if host.is_empty() && port == -1 {
                    Some(String::new())
                } else if port >= 0 {
                    Some(format!("{}:{}", authority_host, port))
                } else {
                    Some(authority_host)
                };
                let (file_no_ref, ref_part) = match file.find('#') {
                    Some(idx) => (&file[..idx], Some(file[idx + 1..].to_string())),
                    None => (file.as_str(), None),
                };
                let (path, query) = match file_no_ref.find('?') {
                    Some(idx) => (file_no_ref[..idx].to_string(), Some(file_no_ref[idx + 1..].to_string())),
                    None => (file_no_ref.to_string(), None),
                };
                let mut parsed = ParsedUrl {
                    protocol,
                    authority,
                    host,
                    port,
                    path,
                    query,
                    ref_part,
                };
                if parsed.host.is_empty() && parsed.port == -1 {
                    parsed.authority = None;
                }

                parsed
            } else {
                return Some(Err("java.lang.NullPointerException".to_string()));
            };

            store_url_fields(ctx.vm, this_id, &parsed);
            Some(ctx.ok_void())
        }

        ("java/net/URL", "getProtocol") => {
            let this_id = ctx.this();
            let pid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("protocol").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(pid as u64))
        }

        ("java/net/URL", "getHost") => {
            let this_id = ctx.this();
            let hid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("host").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(hid as u64))
        }

        ("java/net/URL", "getPort") => {
            let this_id = ctx.this();
            let pt = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("port").copied().unwrap_or(u32::MAX),
                _ => u32::MAX,
            };

            Some(ctx.ok_val(pt as u64))
        }

        ("java/net/URL", "getDefaultPort") => {
            let this_id = ctx.this();
            let proto = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let pid = fields.get("protocol").copied().unwrap_or(0);

                    ctx.vm.heap.get_string(pid).unwrap_or("").to_string()
                }
                _ => String::new(),
            };

            let port: i32 = match proto.as_str() {
                "http" => 80,
                "https" => 443,
                "ftp" => 21,
                _ => -1,
            };

            Some(ctx.ok_val(port as u32 as u64))
        }

        ("java/net/URL", "getPath") => {
            let this_id = ctx.this();
            let pid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_PATH).copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(pid as u64))
        }

        ("java/net/URL", "getFile") => {
            let this_id = ctx.this();
            let (path, q) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let pid = fields.get(crate::vm::FIELD_PATH).copied().unwrap_or(0);
                    let qid = fields.get("query").copied().unwrap_or(0);

                    (
                        ctx.vm.heap.get_string(pid).unwrap_or("").to_string(),
                        ctx.vm.heap.get_string(qid).map(|s| s.to_string()),
                    )
                }
                _ => (String::new(), None),
            };

            let full = match q {
                Some(query) => format!("{}?{}", path, query),
                None => path,
            };

            let fid = ctx.vm.heap.alloc_string(&full);
            Some(ctx.ok_val(fid as u64))
        }

        ("java/net/URL", "getQuery") => {
            let this_id = ctx.this();
            let qid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("query").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(qid as u64))
        }

        ("java/net/URL", "getRef") => {
            let this_id = ctx.this();
            let rid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("ref").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(rid as u64))
        }

        ("java/net/URL", "getAuthority") => {
            let authority_id = field_u32(ctx.vm, ctx.this(), "authority");
            Some(ctx.ok_val(authority_id as u64))
        }

        ("java/net/URL", "getUserInfo") => {
            let authority = string_field(ctx.vm, ctx.this(), "authority");
            match authority.and_then(|authority| authority.rfind('@').map(|idx| authority[..idx].to_string())) {
                Some(user_info) => {
                    let id = ctx.vm.heap.alloc_string(&user_info);
                    Some(ctx.ok_val(id as u64))
                }
                None => Some(ctx.ok_val(0)),
            }
        }

        ("java/net/URL", crate::vm::METHOD_TO_STRING) | ("java/net/URL", "toExternalForm") => {
            let this_id = ctx.this();
            let sid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("spec").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(sid as u64))
        }

        ("java/net/URL", "toURI") => {
            let spec = string_field(ctx.vm, ctx.this(), "spec").unwrap_or_default();
            if let Err(e) = parse_uri(&spec) {
                return Some(Err(e));
            }

            let uid = alloc_uri(ctx.vm, &spec);
            Some(ctx.ok_val(uid as u64))
        }

        ("java/net/URL", "openConnection") => {
            let this_id = ctx.this();
            let proto = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let pid = fields.get("protocol").copied().unwrap_or(0);

                    ctx.vm.heap.get_string(pid).unwrap_or("").to_string()
                }
                _ => String::new(),
            };

            let mut conn_fields = crate::hash::InternalMap::default();
            conn_fields.insert(crate::vm::FIELD_URL.to_string(), this_id);
            conn_fields.insert("connected".to_string(), 0);
            conn_fields.insert("doInput".to_string(), 1);
            conn_fields.insert("doOutput".to_string(), 0);
            conn_fields.insert("connectTimeout".to_string(), 0);
            conn_fields.insert("readTimeout".to_string(), 0);
            conn_fields.insert("useCaches".to_string(), 1);
            conn_fields.insert("responseCode".to_string(), 0);

            let def_method = ctx.vm.heap.alloc_string("GET");
            conn_fields.insert(crate::vm::FIELD_METHOD.to_string(), def_method);

            let class_name = if proto == "http" || proto == "https" {
                crate::vm::intern_class_name("Ljava/net/HttpURLConnection;")
            } else {
                crate::vm::intern_class_name("Ljava/net/URLConnection;")
            };

            let conn_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name,
                fields: conn_fields.into(),
            });

            Some(ctx.ok_val(conn_id as u64))
        }

        ("java/net/URL", "openStream") => {
            let this_id = ctx.this();
            let mut conn_fields = crate::hash::InternalMap::default();
            conn_fields.insert(crate::vm::FIELD_URL.to_string(), this_id);
            conn_fields.insert("connected".to_string(), 0);
            conn_fields.insert("doInput".to_string(), 1);
            conn_fields.insert("doOutput".to_string(), 0);

            let def_method = ctx.vm.heap.alloc_string("GET");
            conn_fields.insert(crate::vm::FIELD_METHOD.to_string(), def_method);
            let conn_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/net/HttpURLConnection;"),
                fields: conn_fields.into(),
            });

            if let Err(e) = execute_connection(ctx.vm, conn_id) {
                return Some(Err(e));
            }

            let code = field_u32(ctx.vm, conn_id, "responseCode") as i32;
            if code >= 400 {
                let url_id = field_u32(ctx.vm, conn_id, crate::vm::FIELD_URL);
                let spec = string_field(ctx.vm, url_id, "spec").unwrap_or_default();
                return Some(Err(format!("java.io.IOException: Server returned HTTP response code: {} for URL: {}", code, spec)));
            }

            let in_id = field_u32(ctx.vm, conn_id, "inputStream");
            Some(ctx.ok_val(in_id as u64))
        }

        ("java/net/URLConnection", "getURL")
        | ("java/net/HttpURLConnection", "getURL")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getURL") => {
            let url_id = field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_URL);
            Some(ctx.ok_val(url_id as u64))
        }

        ("java/net/URLConnection", "connect")
        | ("java/net/HttpURLConnection", "connect")
        | ("sun/net/www/protocol/http/HttpURLConnection", "connect") => {
            let this_id = ctx.this();
            let is_connected = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("connected").copied().unwrap_or(0),
                _ => 0,
            };

            if is_connected == 0 {
                if let Err(e) = execute_connection(ctx.vm, this_id) {
                    return Some(Err(e));
                }
            }

            Some(ctx.ok_void())
        }

        ("java/net/HttpURLConnection", "getResponseCode")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getResponseCode") => {
            let this_id = ctx.this();
            let (is_conn, code) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    (
                        fields.get("connected").copied().unwrap_or(0),
                        fields.get("responseCode").copied().unwrap_or(0),
                    )
                }
                _ => (0, 0),
            };

            if is_conn == 0 && code == 0 {
                if let Err(e) = execute_connection(ctx.vm, this_id) {
                    return Some(Err(e));
                }
            }

            let final_code = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("responseCode").copied().unwrap_or(0),
                _ => 0,
            };

            if final_code == 0 {
                return Some(Err("java.io.IOException: no response code".to_string()));
            }

            Some(ctx.ok_val(final_code as u64))
        }

        ("java/net/HttpURLConnection", "getResponseMessage")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getResponseMessage") => {
            let this_id = ctx.this();
            let (is_conn, msg_id) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    (
                        fields.get("connected").copied().unwrap_or(0),
                        fields.get("responseMessage").copied().unwrap_or(0),
                    )
                }
                _ => (0, 0),
            };

            if is_conn == 0 && msg_id == 0 {
                if let Err(e) = execute_connection(ctx.vm, this_id) {
                    return Some(Err(e));
                }
            }

            let final_msg = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("responseMessage").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(final_msg as u64))
        }

        ("java/net/URLConnection", "getInputStream")
        | ("java/net/HttpURLConnection", "getInputStream")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getInputStream") => {
            let this_id = ctx.this();
            let do_input = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("doInput").copied().unwrap_or(1),
                _ => 1,
            };
            if do_input == 0 {
                return Some(Err("java.net.ProtocolException: Cannot read from URLConnection if doInput=false (call setDoInput(true))".to_string()));
            }

            if let Err(e) = ensure_connected(ctx.vm, this_id) {
                return Some(Err(e));
            }

            let code = field_u32(ctx.vm, this_id, "responseCode");
            let in_id = field_u32(ctx.vm, this_id, "inputStream");

            if code == 0 && in_id == 0 {
                return Some(Err("java.io.IOException: no response".to_string()));
            }

            if code >= 400 {
                let url_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_URL);
                let spec = string_field(ctx.vm, url_id, "spec").unwrap_or_default();
                return Some(Err(format!("java.io.IOException: Server returned HTTP response code: {} for URL: {}", code, spec)));
            }

            Some(ctx.ok_val(in_id as u64))
        }

        ("java/net/HttpURLConnection", "getErrorStream")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getErrorStream") => {
            let this_id = ctx.this();
            let err_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("errorStream").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(err_id as u64))
        }

        ("java/net/URLConnection", "getOutputStream")
        | ("java/net/HttpURLConnection", "getOutputStream")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getOutputStream") => {
            let this_id = ctx.this();
            let do_out = field_u32(ctx.vm, this_id, "doOutput") != 0;
            if !do_out {
                return Some(Err("java.net.ProtocolException: cannot write to a URLConnection if doOutput=false".to_string()));
            }

            let existing = field_u32(ctx.vm, this_id, "outputStream");
            if existing != 0 {
                return Some(ctx.ok_val(existing as u64));
            }

            if field_u32(ctx.vm, this_id, "connected") != 0 {
                return Some(Err("java.net.ProtocolException: Cannot write output after reading input".to_string()));
            }

            if string_field(ctx.vm, this_id, crate::vm::FIELD_METHOD).as_deref() == Some("GET") {
                let post_id = ctx.vm.heap.alloc_string("POST");
                set_field(ctx.vm, this_id, crate::vm::FIELD_METHOD, post_id);
            }

            let out_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/ByteArrayOutputStream;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("outputStream".to_string(), out_id);
            }

            Some(ctx.ok_val(out_id as u64))
        }

        ("java/net/HttpURLConnection", "setRequestMethod")
        | ("sun/net/www/protocol/http/HttpURLConnection", "setRequestMethod") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "connected") != 0 {
                return Some(Err("java.net.ProtocolException: Can't reset method: already connected".to_string()));
            }

            if ctx.arg(1) == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let method = ctx.string_arg(1);
            match method.as_str() {
                "GET" | "POST" | "HEAD" | "OPTIONS" | "PUT" | "DELETE" | "TRACE" => {}
                _ => return Some(Err(format!("java.net.ProtocolException: Invalid HTTP method: {}", method))),
            }

            let mid = ctx.vm.heap.alloc_string(&method);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_METHOD.to_string(), mid);
            }

            Some(ctx.ok_void())
        }

        ("java/net/HttpURLConnection", "getRequestMethod")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getRequestMethod") => {
            let this_id = ctx.this();
            let mid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_METHOD).copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(mid as u64))
        }

        ("java/net/URLConnection", "setRequestProperty")
        | ("java/net/HttpURLConnection", "setRequestProperty")
        | ("sun/net/www/protocol/http/HttpURLConnection", "setRequestProperty")
        | ("java/net/URLConnection", "addRequestProperty")
        | ("java/net/HttpURLConnection", "addRequestProperty")
        | ("sun/net/www/protocol/http/HttpURLConnection", "addRequestProperty") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "connected") != 0 {
                return Some(Err("java.lang.IllegalStateException: Already connected".to_string()));
            }

            if ctx.arg(1) == 0 {
                return Some(Err("java.lang.NullPointerException: key is null".to_string()));
            }

            let key = ctx.string_arg(1);
            let val = ctx.string_arg(2);
            if let Err(e) = validate_header(&key, &val) {
                return Some(Err(e));
            }

            let replace = ctx.method == "setRequestProperty";
            let existing = if replace {
                match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        let count = fields.get("req_hdr_count").copied().unwrap_or(0).min(MAX_REQUEST_HEADERS);
                        (0..count).find(|&i| {
                            let kid = fields.get(&format!("req_hdr_k_{}", i)).copied().unwrap_or(0);
                            ctx.vm.heap.get_string(kid).map_or(false, |k| k.eq_ignore_ascii_case(&key))
                        })
                    }
                    _ => None,
                }
            } else {
                None
            };

            let kid = ctx.vm.heap.alloc_string(&key);
            let vid = if ctx.arg(2) == 0 { 0 } else { ctx.vm.heap.alloc_string(&val) };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                if let Some(i) = existing {
                    fields.insert(format!("req_hdr_v_{}", i), vid);
                } else {
                    let count = fields.get("req_hdr_count").copied().unwrap_or(0);
                    if count >= MAX_REQUEST_HEADERS {
                        return Some(Err("java.lang.IllegalArgumentException: too many request headers".to_string()));
                    }

                    fields.insert(format!("req_hdr_k_{}", count), kid);
                    fields.insert(format!("req_hdr_v_{}", count), vid);
                    fields.insert("req_hdr_count".to_string(), count + 1);
                }
            }

            Some(ctx.ok_void())
        }

        ("java/net/URLConnection", "getRequestProperty")
        | ("java/net/HttpURLConnection", "getRequestProperty")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getRequestProperty") => {
            let this_id = ctx.this();
            if ctx.arg(1) == 0 {
                return Some(Err("java.lang.NullPointerException: key is null".to_string()));
            }

            let key = ctx.string_arg(1);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let count = fields.get("req_hdr_count").copied().unwrap_or(0).min(MAX_REQUEST_HEADERS);
                for i in 0..count {
                    let kid = fields.get(&format!("req_hdr_k_{}", i)).copied().unwrap_or(0);
                    let k = ctx.vm.heap.get_string(kid).unwrap_or("");

                    if k.eq_ignore_ascii_case(&key) {
                        let vid = fields.get(&format!("req_hdr_v_{}", i)).copied().unwrap_or(0);
                        return Some(ctx.ok_val(vid as u64));
                    }
                }
            }

            Some(ctx.ok_val(0))
        }

        ("java/net/URLConnection", "getHeaderField")
        | ("java/net/HttpURLConnection", "getHeaderField")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getHeaderField")
        | ("java/net/URLConnection", "getHeaderFieldKey")
        | ("java/net/HttpURLConnection", "getHeaderFieldKey")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getHeaderFieldKey") => {
            let this_id = ctx.this();
            if let Err(e) = ensure_connected(ctx.vm, this_id) {
                return Some(Err(e));
            }

            let by_index = ctx.method == "getHeaderFieldKey"
                || ctx.sig.map_or(false, |sig| sig.starts_with("(I)"))
                || ctx.shorty == "LI"
                || (ctx.arg(1) != 0 && ctx.vm.heap.get_string(ctx.arg(1)).is_none());
            if by_index {
                let index = ctx.arg_i32(1);
                if index == 0 {
                    if ctx.method == "getHeaderFieldKey" {
                        return Some(ctx.ok_val(0));
                    }

                    let status_line_id = field_u32(ctx.vm, this_id, "statusLine");
                    return Some(ctx.ok_val(status_line_id as u64));
                }

                let count = field_u32(ctx.vm, this_id, "hdr_count").min(MAX_RESPONSE_HEADERS as u32) as i32;
                if index < 1 || index > count {
                    return Some(ctx.ok_val(0));
                }

                let field_name = if ctx.method == "getHeaderFieldKey" {
                    format!("hdr_k_{}", index - 1)
                } else {
                    format!("hdr_v_{}", index - 1)
                };
                let value_id = field_u32(ctx.vm, this_id, &field_name);
                return Some(ctx.ok_val(value_id as u64));
            }

            if ctx.arg(1) == 0 {
                let status_line_id = field_u32(ctx.vm, this_id, "statusLine");
                return Some(ctx.ok_val(status_line_id as u64));
            }

            let key = ctx.string_arg(1);
            let count = field_u32(ctx.vm, this_id, "hdr_count").min(MAX_RESPONSE_HEADERS as u32);
            for i in 0..count {
                let kid = field_u32(ctx.vm, this_id, &format!("hdr_k_{}", i));
                let k = ctx.vm.heap.get_string(kid).unwrap_or("");
                if k.eq_ignore_ascii_case(&key) {
                    let vid = field_u32(ctx.vm, this_id, &format!("hdr_v_{}", i));
                    return Some(ctx.ok_val(vid as u64));
                }
            }

            Some(ctx.ok_val(0))
        }

        ("java/net/URLConnection", "getContentLength")
        | ("java/net/HttpURLConnection", "getContentLength")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getContentLength") => {
            let this_id = ctx.this();
            if let Err(e) = ensure_connected(ctx.vm, this_id) {
                return Some(Err(e));
            }

            let len = header_content_length(ctx.vm, this_id);
            let len = if len > i32::MAX as i64 { -1 } else { len as i32 };
            Some(ctx.ok_val(len as u32 as u64))
        }

        ("java/net/URLConnection", "getContentLengthLong")
        | ("java/net/HttpURLConnection", "getContentLengthLong")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getContentLengthLong") => {
            let this_id = ctx.this();
            if let Err(e) = ensure_connected(ctx.vm, this_id) {
                return Some(Err(e));
            }

            let len = header_content_length(ctx.vm, this_id);
            Some(ctx.ok_val(len as u64))
        }

        ("java/net/URLConnection", "getContentType")
        | ("java/net/HttpURLConnection", "getContentType")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getContentType") => {
            let this_id = ctx.this();
            if let Err(e) = ensure_connected(ctx.vm, this_id) {
                return Some(Err(e));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let count = fields.get("hdr_count").copied().unwrap_or(0).min(MAX_RESPONSE_HEADERS as u32);
                for i in 0..count {
                    let kid = fields.get(&format!("hdr_k_{}", i)).copied().unwrap_or(0);
                    let k = ctx.vm.heap.get_string(kid).unwrap_or("");

                    if k.eq_ignore_ascii_case("content-type") {
                        let vid = fields.get(&format!("hdr_v_{}", i)).copied().unwrap_or(0);
                        return Some(ctx.ok_val(vid as u64));
                    }
                }
            }

            Some(ctx.ok_val(0))
        }

        ("java/net/URLConnection", "setDoInput")
        | ("java/net/HttpURLConnection", "setDoInput")
        | ("sun/net/www/protocol/http/HttpURLConnection", "setDoInput") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "connected") != 0 {
                return Some(Err("java.lang.IllegalStateException: Already connected".to_string()));
            }

            set_field(ctx.vm, this_id, "doInput", ctx.arg(1));
            Some(ctx.ok_void())
        }

        ("java/net/URLConnection", "getDoInput")
        | ("java/net/HttpURLConnection", "getDoInput")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getDoInput") => {
            let this_id = ctx.this();
            let b = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("doInput").copied().unwrap_or(1),
                _ => 1,
            };

            Some(ctx.ok_bool(b != 0))
        }

        ("java/net/URLConnection", "setDoOutput")
        | ("java/net/HttpURLConnection", "setDoOutput")
        | ("sun/net/www/protocol/http/HttpURLConnection", "setDoOutput") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "connected") != 0 {
                return Some(Err("java.lang.IllegalStateException: Already connected".to_string()));
            }

            let do_output = ctx.arg(1);
            set_field(ctx.vm, this_id, "doOutput", do_output);
            if do_output != 0 && string_field(ctx.vm, this_id, crate::vm::FIELD_METHOD).as_deref() == Some("GET") {
                let post_id = ctx.vm.heap.alloc_string("POST");
                set_field(ctx.vm, this_id, crate::vm::FIELD_METHOD, post_id);
            }

            Some(ctx.ok_void())
        }

        ("java/net/URLConnection", "getDoOutput")
        | ("java/net/HttpURLConnection", "getDoOutput")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getDoOutput") => {
            let this_id = ctx.this();
            let b = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("doOutput").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_bool(b != 0))
        }

        ("java/net/URLConnection", "setConnectTimeout")
        | ("java/net/HttpURLConnection", "setConnectTimeout")
        | ("sun/net/www/protocol/http/HttpURLConnection", "setConnectTimeout") => {
            let this_id = ctx.this();
            let to = match validate_timeout(ctx.arg_i32(1)) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("connectTimeout".to_string(), to);
            }

            Some(ctx.ok_void())
        }

        ("java/net/URLConnection", "getConnectTimeout")
        | ("java/net/HttpURLConnection", "getConnectTimeout")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getConnectTimeout") => {
            let this_id = ctx.this();
            let to = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("connectTimeout").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(to as u64))
        }

        ("java/net/URLConnection", "setReadTimeout")
        | ("java/net/HttpURLConnection", "setReadTimeout")
        | ("sun/net/www/protocol/http/HttpURLConnection", "setReadTimeout") => {
            let this_id = ctx.this();
            let to = match validate_timeout(ctx.arg_i32(1)) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("readTimeout".to_string(), to);
            }

            Some(ctx.ok_void())
        }

        ("java/net/URLConnection", "getReadTimeout")
        | ("java/net/HttpURLConnection", "getReadTimeout")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getReadTimeout") => {
            let this_id = ctx.this();
            let to = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("readTimeout").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(to as u64))
        }

        ("java/net/HttpURLConnection", "disconnect")
        | ("sun/net/www/protocol/http/HttpURLConnection", "disconnect") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("connected".to_string(), 0);
            }

            Some(ctx.ok_void())
        }
        ("java/net/HttpURLConnection", "usingProxy") => Some(ctx.ok_bool(false)),

        ("java/net/HttpURLConnection", "setFollowRedirects")
        | ("sun/net/www/protocol/http/HttpURLConnection", "setFollowRedirects") => {
            FOLLOW_REDIRECTS.store(ctx.arg(0) != 0, Ordering::SeqCst);
            Some(ctx.ok_void())
        }

        ("java/net/HttpURLConnection", "getFollowRedirects")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getFollowRedirects") => {
            Some(ctx.ok_bool(FOLLOW_REDIRECTS.load(Ordering::SeqCst)))
        }

        ("java/net/HttpURLConnection", "setInstanceFollowRedirects")
        | ("sun/net/www/protocol/http/HttpURLConnection", "setInstanceFollowRedirects") => {
            let this_id = ctx.this();
            set_field(ctx.vm, this_id, "followRedirectsSet", 1);
            set_field(ctx.vm, this_id, "followRedirects", ctx.arg(1));
            Some(ctx.ok_void())
        }

        ("java/net/HttpURLConnection", "getInstanceFollowRedirects")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getInstanceFollowRedirects") => {
            let this_id = ctx.this();
            let follow = if field_u32(ctx.vm, this_id, "followRedirectsSet") != 0 {
                field_u32(ctx.vm, this_id, "followRedirects") != 0
            } else {
                FOLLOW_REDIRECTS.load(Ordering::SeqCst)
            };
            Some(ctx.ok_bool(follow))
        }

        ("java/net/HttpURLConnection", "setChunkedStreamingMode")
        | ("sun/net/www/protocol/http/HttpURLConnection", "setChunkedStreamingMode") => {
            let this_id = ctx.this();
            let (connected, fixed_set) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("connected").copied().unwrap_or(0) != 0,
                    fields.get("fixedLenSet").copied().unwrap_or(0) != 0,
                ),
                _ => (false, false),
            };

            if connected {
                return Some(Err("java.lang.IllegalStateException: Already connected".to_string()));
            }

            if fixed_set {
                return Some(Err("java.lang.IllegalStateException: Already in fixed length streaming mode".to_string()));
            }

            let chunk_length = ctx.arg_i32(1);
            let chunk_length = if chunk_length <= 0 { DEFAULT_CHUNK_LENGTH } else { chunk_length };
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("chunkedSet".to_string(), 1);
                fields.insert("chunkLength".to_string(), chunk_length as u32);
            }

            Some(ctx.ok_void())
        }

        ("java/net/HttpURLConnection", "setFixedLengthStreamingMode")
        | ("sun/net/www/protocol/http/HttpURLConnection", "setFixedLengthStreamingMode") => {
            let this_id = ctx.this();
            let fixed_length = if ctx.args.len() >= 3 {
                ctx.arg_u64(1) as i64
            } else {
                ctx.arg_i32(1) as i64
            };

            if fixed_length < 0 {
                return Some(Err("java.lang.IllegalArgumentException: contentLength < 0".to_string()));
            }

            let (connected, chunked_set) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("connected").copied().unwrap_or(0) != 0,
                    fields.get("chunkedSet").copied().unwrap_or(0) != 0,
                ),
                _ => (false, false),
            };

            if connected {
                return Some(Err("java.lang.IllegalStateException: Already connected".to_string()));
            }

            if chunked_set {
                return Some(Err("java.lang.IllegalStateException: Already in chunked streaming mode".to_string()));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("fixedLenSet".to_string(), 1);
                fields.insert("fixedLenLo".to_string(), fixed_length as u64 as u32);
                fields.insert("fixedLenHi".to_string(), ((fixed_length as u64) >> 32) as u32);
            }

            Some(ctx.ok_void())
        }

        ("java/net/ServerSocket", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() > 1 {
                let port = match validate_port(ctx.arg_i32(1)) {
                    Ok(p) => p,
                    Err(e) => return Some(Err(e)),
                };

                let backlog = if ctx.args.len() >= 3 { ctx.arg_i32(2) } else { DEFAULT_BACKLOG };
                let ip = if ctx.args.len() >= 4 && ctx.arg(3) != 0 {
                    match inet_address_ip(ctx.vm, ctx.arg(3)) {
                        Some(ip) => ip,
                        None => return Some(Err("java.net.SocketException: invalid bind address".to_string())),
                    }
                } else {
                    IpAddr::V4(Ipv4Addr::UNSPECIFIED)
                };

                if let Err(e) = bind_server_socket(ctx.vm, this_id, ip, port, backlog) {
                    return Some(Err(e));
                }
            } else if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("handle".to_string(), 0);
                fields.insert("bound".to_string(), 0);
                fields.insert(crate::vm::FIELD_CLOSED.to_string(), 0);
                fields.insert("port".to_string(), 0);
                fields.insert("soTimeout".to_string(), 0);
            }

            Some(ctx.ok_void())
        }

        ("java/net/ServerSocket", "bind") => {
            let this_id = ctx.this();
            let endpoint_id = ctx.arg(1);
            let (ip, port) = if endpoint_id != 0 {
                let port = match ctx.vm.heap.get(endpoint_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get("port").copied().unwrap_or(0) as i32,
                    _ => return Some(Err("java.net.SocketException: invalid endpoint".to_string())),
                };

                let port = match validate_port(port) {
                    Ok(p) => p,
                    Err(e) => return Some(Err(e)),
                };

                let ip = match endpoint_ip(ctx.vm, endpoint_id) {
                    Ok(ip) => ip,
                    Err(e) => return Some(Err(e)),
                };

                (ip, port)
            } else {
                (IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
            };

            let backlog = if ctx.args.len() >= 3 { ctx.arg_i32(2) } else { DEFAULT_BACKLOG };
            if let Err(e) = bind_server_socket(ctx.vm, this_id, ip, port, backlog) {
                return Some(Err(e));
            }

            Some(ctx.ok_void())
        }

        ("java/net/ServerSocket", crate::vm::METHOD_ACCEPT) => {
            let this_id = ctx.this();
            let handle = field_u32(ctx.vm, this_id, "handle");
            let closed = server_socket_closed(ctx.vm, this_id);
            let so_timeout = field_u32(ctx.vm, this_id, "soTimeout");

            if closed {
                return Some(Err("java.net.SocketException: Socket is closed".to_string()));
            }

            let listener_arc = lookup_listener(ctx.vm, handle);

            let listener_arc = match listener_arc {
                Some(l) => l,
                None => return Some(Err("java.net.SocketException: ServerSocket is not bound or closed".to_string())),
            };

            let listener = {
                let guard = match listener_arc.lock() {
                    Ok(l) => l,
                    Err(e) => return Some(Err(e.to_string())),
                };

                match guard.try_clone() {
                    Ok(clone) => clone,
                    Err(e) => return Some(Err(format!("java.io.IOException: {}", e))),
                }
            };

            let vm_ref = &*ctx.vm;
            let (stream, remote_addr) = match accept_with_timeout(&listener, so_timeout, || {
                match vm_ref.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_CLOSED).copied().unwrap_or(0) != 0,
                    _ => true,
                }
            }) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };

            let local_port = stream.local_addr().map(|a| a.port()).unwrap_or(0);
            let local_ip_id = ctx.vm.heap.alloc_string(&stream.local_addr().map(|a| java_ip_string(a.ip())).unwrap_or_default());
            let remote_ip_id = ctx.vm.heap.alloc_string(&java_ip_string(remote_addr.ip()));
            let s_handle = next_handle();

            if let Ok(mut map) = SOCKETS.lock() {
                map.insert(s_handle, (vm_key(ctx.vm), Arc::new(Mutex::new(stream))));
            }

            let mut sf = crate::hash::InternalMap::default();
            sf.insert("handle".to_string(), s_handle);
            sf.insert("connected".to_string(), 1);
            sf.insert("bound".to_string(), 1);
            sf.insert(crate::vm::FIELD_CLOSED.to_string(), 0);
            sf.insert("port".to_string(), remote_addr.port() as u32);
            sf.insert("localPort".to_string(), local_port as u32);
            sf.insert("soTimeout".to_string(), 0);
            sf.insert("tcpNoDelay".to_string(), 0);
            sf.insert("inputStream".to_string(), 0);
            sf.insert("outputStream".to_string(), 0);
            sf.insert("localIp".to_string(), local_ip_id);
            sf.insert("remoteIp".to_string(), remote_ip_id);

            let sock_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/net/Socket;"),
                fields: sf.into(),
            });

            Some(ctx.ok_val(sock_id as u64))
        }

        ("java/net/ServerSocket", crate::vm::METHOD_CLOSE) => {
            let this_id = ctx.this();
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("handle").copied().unwrap_or(0),
                _ => 0,
            };

            close_socket_handle_for(ctx.vm, handle);
            set_field(ctx.vm, this_id, crate::vm::FIELD_CLOSED, 1);
            Some(ctx.ok_void())
        }

        ("java/net/ServerSocket", "getLocalPort") => {
            let this_id = ctx.this();
            let pt = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) if fields.get("bound").copied().unwrap_or(0) != 0 => fields.get("port").copied().unwrap_or(0),
                _ => u32::MAX,
            };

            Some(ctx.ok_val(pt as u64))
        }

        ("java/net/ServerSocket", "getInetAddress") => {
            let this_id = ctx.this();
            let ip = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) if fields.get("bound").copied().unwrap_or(0) != 0 => {
                    let ip_id = fields.get("bindIp").copied().unwrap_or(0);
                    ctx.vm.heap.get_string(ip_id).and_then(|s| s.parse::<IpAddr>().ok())
                }
                _ => None,
            };

            match ip {
                Some(ip) => {
                    let id = alloc_inet_address(ctx.vm, "", ip);
                    Some(ctx.ok_val(id as u64))
                }
                None => Some(ctx.ok_val(0)),
            }
        }

        ("java/net/ServerSocket", "getLocalSocketAddress") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "bound") == 0 {
                return Some(ctx.ok_val(0));
            }

            let bind_ip = string_field(ctx.vm, this_id, "bindIp").unwrap_or_default();
            let ip = match bind_ip.parse::<IpAddr>() {
                Ok(ip) => ip,
                Err(_) => return Some(ctx.ok_val(0)),
            };
            let addr_id = alloc_inet_address(ctx.vm, "", ip);
            let port = field_u32(ctx.vm, this_id, "port") as i32;
            let id = alloc_inet_socket_address(ctx.vm, 0, addr_id, port, false);
            Some(ctx.ok_val(id as u64))
        }

        ("java/net/ServerSocket", "isBound") => {
            let this_id = ctx.this();
            let bound = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("bound").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_bool(bound != 0))
        }

        ("java/net/ServerSocket", "isClosed") => {
            Some(ctx.ok_bool(server_socket_closed(ctx.vm, ctx.this())))
        }

        ("java/net/ServerSocket", "setSoTimeout") => {
            let this_id = ctx.this();
            let timeout = match validate_timeout(ctx.arg_i32(1)) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };

            if server_socket_closed(ctx.vm, this_id) {
                return Some(Err("java.net.SocketException: Socket is closed".to_string()));
            }

            set_field(ctx.vm, this_id, "soTimeout", timeout);
            Some(ctx.ok_void())
        }

        ("java/net/ServerSocket", "getSoTimeout") => {
            let this_id = ctx.this();
            if server_socket_closed(ctx.vm, this_id) {
                return Some(Err("java.net.SocketException: Socket is closed".to_string()));
            }

            Some(ctx.ok_val(field_u32(ctx.vm, this_id, "soTimeout") as u64))
        }

        ("java/net/Socket", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() >= 3 {
                let first_arg = ctx.arg(1);
                let port = match validate_port(ctx.arg_i32(2)) {
                    Ok(p) => p,
                    Err(e) => return Some(Err(e)),
                };

                let ips = if first_arg == 0 {
                    vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]
                } else if matches!(ctx.vm.heap.get(first_arg), Some(DalvikObject::Instance { class_name, .. }) if class_name.contains("InetAddress")) {
                    match inet_address_ip(ctx.vm, first_arg) {
                        Some(ip) => vec![ip],
                        None => return Some(Err("java.net.UnknownHostException: invalid address".to_string())),
                    }
                } else {
                    let host = ctx.string_arg(1);
                    match resolve_host(host.trim().trim_start_matches('[').trim_end_matches(']')) {
                        Ok(ips) => ips,
                        Err(e) => return Some(Err(e)),
                    }
                };
                if ctx.args.len() >= 5 {
                    if let Err(e) = validate_port(ctx.arg_i32(4)) {
                        return Some(Err(e));
                    }
                }

                let addrs: Vec<SocketAddr> = ips.iter().map(|ip| SocketAddr::new(*ip, port)).collect();
                let stream = match connect_tcp(&addrs, 0) {
                    Ok(stream) => stream,
                    Err(e) => return Some(Err(e)),
                };

                if let Err(e) = store_connected_socket(ctx.vm, this_id, stream, port) {
                    return Some(Err(e));
                }
            } else if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("handle".to_string(), 0);
                fields.insert("connected".to_string(), 0);
                fields.insert("bound".to_string(), 0);
                fields.insert(crate::vm::FIELD_CLOSED.to_string(), 0);
                fields.insert("port".to_string(), 0);
                fields.insert("localPort".to_string(), 0);
                fields.insert("soTimeout".to_string(), 0);
                fields.insert("tcpNoDelay".to_string(), 0);
                fields.insert("inputStream".to_string(), 0);
                fields.insert("outputStream".to_string(), 0);
            }

            Some(ctx.ok_void())
        }

        ("java/net/Socket", "connect") => {
            let this_id = ctx.this();
            let endpoint_id = ctx.arg(1);
            let timeout = match validate_timeout(ctx.args.get(2).copied().unwrap_or(0) as i32) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };

            if socket_closed(ctx.vm, this_id) {
                return Some(Err("java.net.SocketException: Socket is closed".to_string()));
            }

            if field_u32(ctx.vm, this_id, "connected") != 0 {
                return Some(Err("java.net.SocketException: already connected".to_string()));
            }

            if endpoint_id == 0 {
                return Some(Err("java.lang.IllegalArgumentException: connect: The address can't be null".to_string()));
            }

            let endpoint_is_inet = matches!(ctx.vm.heap.get(endpoint_id), Some(DalvikObject::Instance { class_name, .. }) if class_name.contains("InetSocketAddress"));
            if !endpoint_is_inet {
                return Some(Err("java.lang.IllegalArgumentException: Unsupported address type".to_string()));
            }

            // Port validation before host resolution: a forged
            // out-of-range port is an IllegalArgumentException even
            // when the host is missing or unresolved.
            let port = match validate_port(field_u32(ctx.vm, endpoint_id, "port") as i32) {
                Ok(p) => p,
                Err(e) => return Some(Err(e)),
            };

            if field_u32(ctx.vm, endpoint_id, "unresolved") != 0 {
                let host = string_field(ctx.vm, endpoint_id, "host").unwrap_or_default();
                return Some(Err(format!("java.net.UnknownHostException: {}", host)));
            }

            let addr_id = field_u32(ctx.vm, endpoint_id, "addr");
            let ips = if addr_id != 0 {
                match inet_address_ip(ctx.vm, addr_id) {
                    Some(ip) => vec![ip],
                    None => return Some(Err("java.net.UnknownHostException: invalid address".to_string())),
                }
            } else {
                let host = string_field(ctx.vm, endpoint_id, "host").unwrap_or_default();
                if host.is_empty() {
                    return Some(Err("java.net.UnknownHostException: unresolved address".to_string()));
                }

                match resolve_host(host.trim().trim_start_matches('[').trim_end_matches(']')) {
                    Ok(ips) => ips,
                    Err(e) => return Some(Err(e)),
                }
            };
            let addrs: Vec<SocketAddr> = ips.iter().map(|ip| SocketAddr::new(*ip, port)).collect();
            let stream = match connect_tcp(&addrs, timeout) {
                Ok(stream) => stream,
                Err(e) => return Some(Err(e)),
            };

            if let Err(e) = store_connected_socket(ctx.vm, this_id, stream, port) {
                return Some(Err(e));
            }

            Some(ctx.ok_void())
        }

        ("java/net/Socket", "getInputStream") | ("java/net/Socket", "getOutputStream") => {
            let this_id = ctx.this();
            if socket_closed(ctx.vm, this_id) {
                return Some(Err("java.net.SocketException: Socket is closed".to_string()));
            }

            if field_u32(ctx.vm, this_id, "connected") == 0 {
                return Some(Err("java.net.SocketException: Socket is not connected".to_string()));
            }

            let field_name = if ctx.method == "getInputStream" { "inputStream" } else { "outputStream" };
            let existing = field_u32(ctx.vm, this_id, field_name);
            if existing != 0 {
                return Some(ctx.ok_val(existing as u64));
            }

            let handle = field_u32(ctx.vm, this_id, "handle");
            let mut strm_fields = crate::hash::InternalMap::default();
            strm_fields.insert("socket".to_string(), this_id);
            strm_fields.insert(crate::vm::FIELD_SOCKET_HANDLE.to_string(), handle);
            strm_fields.insert(crate::vm::FIELD_CLOSED.to_string(), 0);
            let class_name = if ctx.method == "getInputStream" {
                crate::vm::intern_class_name("Ljava/net/SocketInputStream;")
            } else {
                crate::vm::intern_class_name("Ljava/net/SocketOutputStream;")
            };
            let strm_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name,
                fields: strm_fields.into(),
            });
            set_field(ctx.vm, this_id, field_name, strm_id);
            Some(ctx.ok_val(strm_id as u64))
        }

        ("java/net/Socket", crate::vm::METHOD_CLOSE) => {
            close_socket_object(ctx.vm, ctx.this());
            Some(ctx.ok_void())
        }

        ("java/net/Socket", "isConnected") => {
            Some(ctx.ok_bool(field_u32(ctx.vm, ctx.this(), "connected") != 0))
        }

        ("java/net/Socket", "isClosed") => {
            Some(ctx.ok_bool(socket_closed(ctx.vm, ctx.this())))
        }

        ("java/net/Socket", "isBound") => {
            let this_id = ctx.this();
            let bound = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("bound").copied().unwrap_or(0) == 1,
                _ => false,
            };

            Some(ctx.ok_bool(bound))
        }

        ("java/net/Socket", "getLocalPort") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "bound") == 0 {
                return Some(ctx.ok_val(u32::MAX as u64));
            }

            Some(ctx.ok_val(field_u32(ctx.vm, this_id, "localPort") as u64))
        }

        ("java/net/Socket", "getInetAddress") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "connected") == 0 {
                return Some(ctx.ok_val(0));
            }

            let ip = string_field(ctx.vm, this_id, "remoteIp").unwrap_or_default();
            match ip.parse::<IpAddr>() {
                Ok(ip) => {
                    let id = alloc_inet_address(ctx.vm, "", ip);
                    Some(ctx.ok_val(id as u64))
                }
                Err(_) => Some(ctx.ok_val(0)),
            }
        }

        ("java/net/Socket", "getLocalAddress") => {
            let this_id = ctx.this();
            let ip = string_field(ctx.vm, this_id, "localIp").unwrap_or_default();
            let ip = ip.parse::<IpAddr>().unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
            let id = alloc_inet_address(ctx.vm, "", ip);
            Some(ctx.ok_val(id as u64))
        }

        ("java/net/Socket", "getRemoteSocketAddress") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "connected") == 0 {
                return Some(ctx.ok_val(0));
            }

            let ip = string_field(ctx.vm, this_id, "remoteIp").unwrap_or_default();
            match ip.parse::<IpAddr>() {
                Ok(ip) => {
                    let addr_id = alloc_inet_address(ctx.vm, "", ip);
                    let port = field_u32(ctx.vm, this_id, "port") as i32;
                    let id = alloc_inet_socket_address(ctx.vm, 0, addr_id, port, false);
                    Some(ctx.ok_val(id as u64))
                }
                Err(_) => Some(ctx.ok_val(0)),
            }
        }

        ("java/net/Socket", "getLocalSocketAddress") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "bound") == 0 {
                return Some(ctx.ok_val(0));
            }

            let ip = string_field(ctx.vm, this_id, "localIp").unwrap_or_default();
            match ip.parse::<IpAddr>() {
                Ok(ip) => {
                    let addr_id = alloc_inet_address(ctx.vm, "", ip);
                    let port = field_u32(ctx.vm, this_id, "localPort") as i32;
                    let id = alloc_inet_socket_address(ctx.vm, 0, addr_id, port, false);
                    Some(ctx.ok_val(id as u64))
                }
                Err(_) => Some(ctx.ok_val(0)),
            }
        }

        ("java/net/Socket", "setSoTimeout") => {
            let this_id = ctx.this();
            let timeout = match validate_timeout(ctx.arg_i32(1)) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };

            if socket_closed(ctx.vm, this_id) {
                return Some(Err("java.net.SocketException: Socket is closed".to_string()));
            }

            set_field(ctx.vm, this_id, "soTimeout", timeout);
            let handle = field_u32(ctx.vm, this_id, "handle");
            if let Some(stream_arc) = lookup_socket(ctx.vm, handle) {
                let stream = match stream_arc.lock() {
                    Ok(stream) => stream,
                    Err(e) => return Some(Err(e.to_string())),
                };
                let duration = if timeout > 0 { Some(Duration::from_millis(timeout as u64)) } else { None };
                if let Err(e) = stream.set_read_timeout(duration) {
                    return Some(Err(format!("java.net.SocketException: {}", e)));
                }
            }

            Some(ctx.ok_void())
        }

        ("java/net/Socket", "getSoTimeout") => {
            let this_id = ctx.this();
            if socket_closed(ctx.vm, this_id) {
                return Some(Err("java.net.SocketException: Socket is closed".to_string()));
            }

            Some(ctx.ok_val(field_u32(ctx.vm, this_id, "soTimeout") as u64))
        }

        ("java/net/Socket", "setTcpNoDelay") => {
            let this_id = ctx.this();
            if socket_closed(ctx.vm, this_id) {
                return Some(Err("java.net.SocketException: Socket is closed".to_string()));
            }

            let no_delay = ctx.arg(1) != 0;
            set_field(ctx.vm, this_id, "tcpNoDelay", if no_delay { 1 } else { 0 });
            let handle = field_u32(ctx.vm, this_id, "handle");
            if let Some(stream_arc) = lookup_socket(ctx.vm, handle) {
                let stream = match stream_arc.lock() {
                    Ok(stream) => stream,
                    Err(e) => return Some(Err(e.to_string())),
                };
                if let Err(e) = stream.set_nodelay(no_delay) {
                    return Some(Err(format!("java.net.SocketException: {}", e)));
                }
            }

            Some(ctx.ok_void())
        }

        ("java/net/Socket", "getTcpNoDelay") => {
            let this_id = ctx.this();
            if socket_closed(ctx.vm, this_id) {
                return Some(Err("java.net.SocketException: Socket is closed".to_string()));
            }

            let handle = field_u32(ctx.vm, this_id, "handle");
            if let Some(stream_arc) = lookup_socket(ctx.vm, handle) {
                let stream = match stream_arc.lock() {
                    Ok(stream) => stream,
                    Err(e) => return Some(Err(e.to_string())),
                };
                return match stream.nodelay() {
                    Ok(no_delay) => Some(ctx.ok_bool(no_delay)),
                    Err(e) => Some(Err(format!("java.net.SocketException: {}", e))),
                };
            }

            Some(ctx.ok_bool(field_u32(ctx.vm, this_id, "tcpNoDelay") != 0))
        }

        ("java/net/SocketInputStream", "read") => {
            let this_id = ctx.this();
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_SOCKET_HANDLE).copied().unwrap_or(0),
                _ => 0,
            };

            let args = ctx.args.to_vec();
            Some(read_socket_stream(ctx.vm, handle, &args))
        }

        ("java/net/SocketInputStream", crate::vm::METHOD_CLOSE) | ("java/net/SocketOutputStream", crate::vm::METHOD_CLOSE) => {
            let this_id = ctx.this();
            let socket_id = field_u32(ctx.vm, this_id, "socket");
            let handle = field_u32(ctx.vm, this_id, crate::vm::FIELD_SOCKET_HANDLE);
            set_field(ctx.vm, this_id, crate::vm::FIELD_CLOSED, 1);
            if socket_id != 0 {
                close_socket_object(ctx.vm, socket_id);
            } else {
                close_socket_handle_for(ctx.vm, handle);
            }

            Some(ctx.ok_void())
        }

        ("java/net/SocketOutputStream", "write") => {
            let this_id = ctx.this();
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_SOCKET_HANDLE).copied().unwrap_or(0),
                _ => 0,
            };

            let args = ctx.args.to_vec();
            Some(write_socket_stream(ctx.vm, handle, &args))
        }

        ("java/net/SocketOutputStream", "flush") => {
            let this_id = ctx.this();
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_SOCKET_HANDLE).copied().unwrap_or(0),
                _ => 0,
            };

            if field_u32(ctx.vm, this_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.io.IOException: Socket is closed".to_string()));
            }

            Some(match lookup_socket(ctx.vm, handle) {
                Some(stream_arc) => stream_arc.lock().map_err(|e| e.to_string()).and_then(|mut stream| stream.flush().map_err(|e| format!("java.io.IOException: {}", e))).map(|_| None),
                None => Err("java.io.IOException: Socket is closed".to_string()),
            })
        }

        ("java/net/URLEncoder", "encode") => {
            if ctx.arg(0) == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let charset = if ctx.args.len() >= 2 {
                match charset_name_arg(ctx, 1) {
                    Ok(charset) => charset,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                TextCharset::Utf8
            };
            let encoded = form_encode(&ctx.string_arg(0), charset);
            let id = ctx.vm.heap.alloc_string(&encoded);
            Some(ctx.ok_val(id as u64))
        }

        ("java/net/URLDecoder", "decode") => {
            if ctx.arg(0) == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let charset = if ctx.args.len() >= 2 {
                match charset_name_arg(ctx, 1) {
                    Ok(charset) => charset,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                TextCharset::Utf8
            };
            match form_decode(&ctx.string_arg(0), charset) {
                Ok(decoded) => {
                    let id = ctx.vm.heap.alloc_string(&decoded);
                    Some(ctx.ok_val(id as u64))
                }
                Err(e) => Some(Err(e)),
            }
        }

        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(vm: &mut Vm, class: &str, method: &str, shorty: &str, sig: Option<&str>, is_static: bool, args: &[u32]) -> Result<Option<u64>, String> {
        let identity = crate::native::NativeIdentity::new(class, method, shorty, sig, is_static);
        let mut ctx = NativeCall::new(vm, &identity, args);
        invoke(&mut ctx).expect("native arm must be handled")
    }

    fn instance(vm: &mut Vm, class: &str) -> u32 {
        vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name(class),
            fields: crate::hash::InternalMap::default().into(),
        })
    }

    fn string_value(vm: &Vm, id: u64) -> Option<String> {
        vm.heap.get_string(id as u32).map(|s| s.to_string())
    }

    fn make_url(vm: &mut Vm, spec: &str) -> u32 {
        let url = instance(vm, "Ljava/net/URL;");
        let spec_id = vm.heap.alloc_string(spec);
        call(vm, "java/net/URL", "<init>", "VL", None, false, &[url, spec_id]).unwrap();
        url
    }

    fn make_uri(vm: &mut Vm, spec: &str) -> u32 {
        let uri = instance(vm, "Ljava/net/URI;");
        let spec_id = vm.heap.alloc_string(spec);
        call(vm, "java/net/URI", "<init>", "VL", None, false, &[uri, spec_id]).unwrap();
        uri
    }

    #[test]
    fn backlog_defaults_when_non_positive() {
        assert_eq!(normalize_backlog(0), DEFAULT_BACKLOG);
        assert_eq!(normalize_backlog(-5), DEFAULT_BACKLOG);
        assert_eq!(normalize_backlog(5), 5);
    }

    #[test]
    fn accept_times_out_and_listener_stays_usable() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let err = accept_with_timeout(&listener, 30, || false).unwrap_err();
        assert!(err.contains("SocketTimeoutException"), "{}", err);

        let addr = listener.local_addr().unwrap();
        let client = TcpStream::connect(addr).unwrap();
        let (stream, _) = accept_with_timeout(&listener, 1000, || false).unwrap();
        drop(stream);
        drop(client);
    }

    #[test]
    fn accept_aborts_when_closed() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let err = accept_with_timeout(&listener, 0, || true).unwrap_err();
        assert!(err.contains("SocketException"), "{}", err);
    }

    #[test]
    fn chunked_framing_splits_and_terminates() {
        let (header, framed) = frame_http_body(b"abcdef", Some(2), None, true).unwrap();
        assert_eq!(header.as_deref(), Some("Transfer-Encoding: chunked\r\n"));
        assert_eq!(framed, b"2\r\nab\r\n2\r\ncd\r\n2\r\nef\r\n0\r\n\r\n");

        let (_, framed) = frame_http_body(b"", Some(0), None, true).unwrap();
        assert_eq!(framed, b"0\r\n\r\n");
    }

    #[test]
    fn fixed_length_framing_validates_body_size() {
        let (header, framed) = frame_http_body(b"abc", None, Some(3), true).unwrap();
        assert_eq!(header.as_deref(), Some("Content-Length: 3\r\n"));
        assert_eq!(framed, b"abc");

        assert!(frame_http_body(b"ab", None, Some(3), true).unwrap_err().contains("insufficient"));
        assert!(frame_http_body(b"abcd", None, Some(3), true).unwrap_err().contains("too many"));
    }

    #[test]
    fn plain_framing_sends_zero_length_for_output() {
        let (header, framed) = frame_http_body(b"", None, None, true).unwrap();
        assert_eq!(header.as_deref(), Some("Content-Length: 0\r\n"));
        assert!(framed.is_empty());

        let (header, _) = frame_http_body(b"", None, None, false).unwrap();
        assert!(header.is_none());
    }

    #[test]
    fn url_parse_lowercases_protocol_and_keeps_empty_path() {
        let parsed = parse_url("HTTP://Example.COM?x=1#frag").unwrap();
        assert_eq!(parsed.protocol, "http");
        assert_eq!(parsed.authority.as_deref(), Some("Example.COM"));
        assert_eq!(parsed.path, "");
        assert_eq!(parsed.query.as_deref(), Some("x=1"));
        assert_eq!(parsed.ref_part.as_deref(), Some("frag"));
        assert_eq!(parsed.external_form(), "http://Example.COM?x=1#frag");

        let parsed = parse_url("mailto:someone@example.com?subject=hi").unwrap();
        assert_eq!(parsed.authority, None);
        assert_eq!(parsed.host, "");
        assert_eq!(parsed.path, "someone@example.com");

        assert!(parse_url("gopher://example.com/").unwrap_err().contains("unknown protocol"));
        assert!(parse_url("example.com/path").unwrap_err().contains("no protocol"));
        assert!(parse_url("http:///path").unwrap_err().contains("no host"));
    }

    #[test]
    fn url_context_resolution_merges_relative_paths() {
        let context = parse_url("http://example.com/a/b/c?old=1#old").unwrap();
        assert_eq!(resolve_url(&context, "d").unwrap().external_form(), "http://example.com/a/b/d");
        assert_eq!(resolve_url(&context, "../d?x=1").unwrap().external_form(), "http://example.com/a/d?x=1");
        assert_eq!(resolve_url(&context, "/x/../y").unwrap().external_form(), "http://example.com/y");
        assert_eq!(resolve_url(&context, "//other.example/p").unwrap().external_form(), "http://other.example/p");
        assert_eq!(resolve_url(&context, "#new").unwrap().external_form(), "http://example.com/a/b/c?old=1#new");
        assert_eq!(resolve_url(&context, "?new=2").unwrap().external_form(), "http://example.com/a/b/c?new=2");
        assert_eq!(resolve_url(&context, "").unwrap().external_form(), "http://example.com/a/b/c?old=1");
        assert_eq!(resolve_url(&context, "https://other.example/p").unwrap().protocol, "https");
        assert!(resolve_url(&context, "gopher://other.example/p").is_err());
    }

    #[test]
    fn uri_parse_components_and_decoding() {
        let parsed = parse_uri("https://user:p%40ss@example.com:8443/a%20b?x=%2F#frag%20ment").unwrap();
        assert_eq!(parsed.scheme.as_deref(), Some("https"));
        assert_eq!(parsed.user_info.as_deref(), Some("user:p%40ss"));
        assert_eq!(parsed.host.as_deref(), Some("example.com"));
        assert_eq!(parsed.port, 8443);
        assert_eq!(percent_decode(parsed.path.as_deref().unwrap()), "/a b");
        assert_eq!(percent_decode(parsed.query.as_deref().unwrap()), "x=/");
        assert_eq!(percent_decode(parsed.fragment.as_deref().unwrap()), "frag ment");

        let opaque = parse_uri("mailto:someone@example.com?subject=hi").unwrap();
        assert_eq!(opaque.opaque.as_deref(), Some("someone@example.com?subject=hi"));
        assert_eq!(opaque.path, None);
        assert_eq!(opaque.query, None);

        let relative = parse_uri("../a%20b?x=1#y").unwrap();
        assert_eq!(relative.scheme, None);
        assert_eq!(relative.path.as_deref(), Some("../a%20b"));

        let registry = parse_uri("http://exa_mple.com/").unwrap();
        assert_eq!(registry.authority.as_deref(), Some("exa_mple.com"));
        assert_eq!(registry.host, None);
        assert_eq!(registry.port, -1);

        let empty_host = parse_uri("file:///tmp/x").unwrap();
        assert_eq!(empty_host.authority.as_deref(), Some(""));
        assert_eq!(empty_host.host.as_deref(), Some(""));
    }

    #[test]
    fn uri_parse_rejects_illegal_syntax() {
        for raw in ["http://example.com/a b", "http://example.com/%zz", "1http://example.com/", "http://example.com/{x}", "http:"] {
            assert!(parse_uri(raw).unwrap_err().contains("URISyntaxException"), "{}", raw);
        }
    }

    #[test]
    fn uri_multi_arg_assembly_quotes_components() {
        let assembled = assemble_uri(Some("https"), Some("user@example.com:8443"), Some("/a b"), Some("x=1 2"), Some("frag ment")).unwrap();
        assert_eq!(assembled, "https://user@example.com:8443/a%20b?x=1%202#frag%20ment");
        assert!(assemble_uri(Some("https"), Some("example.com"), Some("relative"), None, None).is_err());
        assert!(assemble_uri(Some("1https"), None, Some("/x"), None, None).is_err());
    }

    #[test]
    fn http_response_keeps_status_line_and_header_length() {
        let response = parse_http_response(b"HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: 5\r\n\r\nhello", false).unwrap();
        assert_eq!(response.code, 404);
        assert_eq!(response.message, "Not Found");
        assert_eq!(response.status_line, "HTTP/1.1 404 Not Found");
        assert_eq!(response.content_length, Some(5));
        assert_eq!(response.body, b"hello");

        let chunked = parse_http_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n", false).unwrap();
        assert_eq!(chunked.content_length, None);
        assert_eq!(chunked.body, b"abc");

        let head = parse_http_response(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n", true).unwrap();
        assert_eq!(head.content_length, Some(5));
        assert!(head.body.is_empty());
    }

    #[test]
    fn redirect_rules_limit_method_status_and_protocol() {
        let current = parse_url("http://example.com/a").unwrap();
        let response = parse_http_response(b"HTTP/1.1 302 Found\r\nLocation: /b\r\nContent-Length: 0\r\n\r\n", false).unwrap();
        assert_eq!(redirect_target(&current, "GET", &response, true).unwrap().external_form(), "http://example.com/b");
        assert!(redirect_target(&current, "POST", &response, true).is_none());
        assert!(redirect_target(&current, "GET", &response, false).is_none());

        let cross = parse_http_response(b"HTTP/1.1 301 Moved\r\nLocation: https://example.com/b\r\nContent-Length: 0\r\n\r\n", false).unwrap();
        assert!(redirect_target(&current, "GET", &cross, true).is_none());

        let permanent = parse_http_response(b"HTTP/1.1 308 Permanent Redirect\r\nLocation: /b\r\nContent-Length: 0\r\n\r\n", false).unwrap();
        assert!(redirect_target(&current, "GET", &permanent, true).is_none());
    }

    #[test]
    fn form_codec_honors_charsets() {
        assert_eq!(form_encode("caf\u{e9} x", TextCharset::Utf8), "caf%C3%A9+x");
        assert_eq!(form_encode("caf\u{e9} x", TextCharset::Iso88591), "caf%E9+x");
        assert_eq!(form_encode("caf\u{e9} x", TextCharset::UsAscii), "caf%3F+x");
        assert_eq!(form_decode("caf%C3%A9+x", TextCharset::Utf8).unwrap(), "caf\u{e9} x");
        assert_eq!(form_decode("caf%E9+x", TextCharset::Iso88591).unwrap(), "caf\u{e9} x");
        assert_eq!(form_decode("caf%E9+x", TextCharset::UsAscii).unwrap(), "caf\u{fffd} x");
        assert!(form_decode("caf%zz", TextCharset::Utf8).unwrap_err().contains("IllegalArgumentException"));
        assert!(form_decode("caf%", TextCharset::Utf8).unwrap_err().contains("IllegalArgumentException"));
        assert!(parse_charset("no-such-charset").unwrap_err().contains("UnsupportedEncodingException"));
        assert_eq!(parse_charset("iso8859-1").unwrap(), TextCharset::Iso88591);
    }

    #[test]
    fn inet_socket_address_resolution_states() {
        let mut vm = Vm::new();
        let wildcard = instance(&mut vm, "Ljava/net/InetSocketAddress;");
        call(&mut vm, "java/net/InetSocketAddress", "<init>", "VI", None, false, &[wildcard, 80]).unwrap();
        assert_ne!(call(&mut vm, "java/net/InetSocketAddress", "getAddress", "L", None, false, &[wildcard]).unwrap().unwrap(), 0);
        assert_eq!(call(&mut vm, "java/net/InetSocketAddress", "isUnresolved", "Z", None, false, &[wildcard]).unwrap(), Some(0));
        let host = call(&mut vm, "java/net/InetSocketAddress", "getHostString", "L", None, false, &[wildcard]).unwrap().unwrap();
        assert_eq!(string_value(&vm, host).as_deref(), Some("0.0.0.0"));
        let text = call(&mut vm, "java/net/InetSocketAddress", crate::vm::METHOD_TO_STRING, "L", None, false, &[wildcard]).unwrap().unwrap();
        assert_eq!(string_value(&vm, text).as_deref(), Some("/0.0.0.0:80"));

        let literal = instance(&mut vm, "Ljava/net/InetSocketAddress;");
        let host_id = vm.heap.alloc_string("127.0.0.1");
        call(&mut vm, "java/net/InetSocketAddress", "<init>", "VLI", None, false, &[literal, host_id, 8080]).unwrap();
        assert_ne!(call(&mut vm, "java/net/InetSocketAddress", "getAddress", "L", None, false, &[literal]).unwrap().unwrap(), 0);
        let text = call(&mut vm, "java/net/InetSocketAddress", crate::vm::METHOD_TO_STRING, "L", None, false, &[literal]).unwrap().unwrap();
        assert_eq!(string_value(&vm, text).as_deref(), Some("127.0.0.1/127.0.0.1:8080"));

        let unresolved = instance(&mut vm, "Ljava/net/InetSocketAddress;");
        let host_id = vm.heap.alloc_string("999.999.999.999");
        call(&mut vm, "java/net/InetSocketAddress", "<init>", "VLI", None, false, &[unresolved, host_id, 80]).unwrap();
        assert_eq!(call(&mut vm, "java/net/InetSocketAddress", "isUnresolved", "Z", None, false, &[unresolved]).unwrap(), Some(1));
        assert_eq!(call(&mut vm, "java/net/InetSocketAddress", "getAddress", "L", None, false, &[unresolved]).unwrap(), Some(0));
        let text = call(&mut vm, "java/net/InetSocketAddress", crate::vm::METHOD_TO_STRING, "L", None, false, &[unresolved]).unwrap().unwrap();
        assert_eq!(string_value(&vm, text).as_deref(), Some("999.999.999.999/<unresolved>:80"));

        let null_host = instance(&mut vm, "Ljava/net/InetSocketAddress;");
        let err = call(&mut vm, "java/net/InetSocketAddress", "<init>", "VLI", Some("(Ljava/lang/String;I)V"), false, &[null_host, 0, 80]).unwrap_err();
        assert!(err.contains("IllegalArgumentException"), "{}", err);

        let localhost_id = vm.heap.alloc_string("localhost");
        let inet = call(&mut vm, "java/net/InetAddress", "getByName", "LL", None, true, &[localhost_id]).unwrap().unwrap() as u32;
        let named = instance(&mut vm, "Ljava/net/InetSocketAddress;");
        call(&mut vm, "java/net/InetSocketAddress", "<init>", "VLI", Some("(Ljava/net/InetAddress;I)V"), false, &[named, inet, 443]).unwrap();
        let host_name = call(&mut vm, "java/net/InetSocketAddress", "getHostName", "L", None, false, &[named]).unwrap().unwrap();
        assert_eq!(string_value(&vm, host_name).as_deref(), Some("localhost"));
        let host_string = call(&mut vm, "java/net/InetSocketAddress", "getHostString", "L", None, false, &[named]).unwrap().unwrap();
        assert_eq!(string_value(&vm, host_string).as_deref(), Some("127.0.0.1"));
    }

    #[test]
    fn socket_options_and_close_state() {
        let mut vm = Vm::new();
        let server = instance(&mut vm, "Ljava/net/ServerSocket;");
        call(&mut vm, "java/net/ServerSocket", "<init>", "VI", None, false, &[server, 0]).unwrap();
        let port = call(&mut vm, "java/net/ServerSocket", "getLocalPort", "I", None, false, &[server]).unwrap().unwrap() as u32;
        let local = call(&mut vm, "java/net/ServerSocket", "getLocalSocketAddress", "L", None, false, &[server]).unwrap().unwrap() as u32;
        assert_ne!(call(&mut vm, "java/net/InetSocketAddress", "getAddress", "L", None, false, &[local]).unwrap().unwrap(), 0);

        let socket = instance(&mut vm, "Ljava/net/Socket;");
        call(&mut vm, "java/net/Socket", "<init>", "V", None, false, &[socket]).unwrap();
        assert_eq!(call(&mut vm, "java/net/Socket", "getLocalPort", "I", None, false, &[socket]).unwrap(), Some(u32::MAX as u64));
        assert!(call(&mut vm, "java/net/Socket", "getInputStream", "L", None, false, &[socket]).unwrap_err().contains("SocketException"));
        call(&mut vm, "java/net/Socket", "setSoTimeout", "VI", None, false, &[socket, 123]).unwrap();
        call(&mut vm, "java/net/Socket", "setTcpNoDelay", "VZ", None, false, &[socket, 1]).unwrap();
        assert_eq!(call(&mut vm, "java/net/Socket", "getSoTimeout", "I", None, false, &[socket]).unwrap(), Some(123));
        assert_eq!(call(&mut vm, "java/net/Socket", "getTcpNoDelay", "Z", None, false, &[socket]).unwrap(), Some(1));
        assert!(call(&mut vm, "java/net/Socket", "connect", "VL", None, false, &[socket, 0]).unwrap_err().contains("IllegalArgumentException"));

        let endpoint = instance(&mut vm, "Ljava/net/InetSocketAddress;");
        let host_id = vm.heap.alloc_string("127.0.0.1");
        call(&mut vm, "java/net/InetSocketAddress", "<init>", "VLI", None, false, &[endpoint, host_id, port]).unwrap();
        call(&mut vm, "java/net/Socket", "connect", "VL", None, false, &[socket, endpoint]).unwrap();
        assert_eq!(call(&mut vm, "java/net/Socket", "getSoTimeout", "I", None, false, &[socket]).unwrap(), Some(123));
        assert_eq!(call(&mut vm, "java/net/Socket", "getTcpNoDelay", "Z", None, false, &[socket]).unwrap(), Some(1));
        assert!(call(&mut vm, "java/net/Socket", "connect", "VL", None, false, &[socket, endpoint]).unwrap_err().contains("SocketException"));

        let input = call(&mut vm, "java/net/Socket", "getInputStream", "L", None, false, &[socket]).unwrap().unwrap();
        let input_again = call(&mut vm, "java/net/Socket", "getInputStream", "L", None, false, &[socket]).unwrap().unwrap();
        assert_eq!(input, input_again);
        let output = call(&mut vm, "java/net/Socket", "getOutputStream", "L", None, false, &[socket]).unwrap().unwrap() as u32;
        let local_port = call(&mut vm, "java/net/Socket", "getLocalPort", "I", None, false, &[socket]).unwrap().unwrap();
        assert_ne!(local_port, u32::MAX as u64);

        call(&mut vm, "java/net/Socket", crate::vm::METHOD_CLOSE, "V", None, false, &[socket]).unwrap();
        assert_eq!(call(&mut vm, "java/net/Socket", "isConnected", "Z", None, false, &[socket]).unwrap(), Some(1));
        assert_eq!(call(&mut vm, "java/net/Socket", "isBound", "Z", None, false, &[socket]).unwrap(), Some(1));
        assert_eq!(call(&mut vm, "java/net/Socket", "isClosed", "Z", None, false, &[socket]).unwrap(), Some(1));
        assert_eq!(call(&mut vm, "java/net/Socket", "getLocalPort", "I", None, false, &[socket]).unwrap(), Some(local_port));
        assert!(call(&mut vm, "java/net/Socket", "setSoTimeout", "VI", None, false, &[socket, 1]).unwrap_err().contains("SocketException"));
        assert!(call(&mut vm, "java/net/Socket", "getTcpNoDelay", "Z", None, false, &[socket]).unwrap_err().contains("SocketException"));
        assert!(call(&mut vm, "java/net/SocketOutputStream", "flush", "V", None, false, &[output]).unwrap_err().contains("IOException"));
        assert!(call(&mut vm, "java/net/Socket", "getOutputStream", "L", None, false, &[socket]).unwrap_err().contains("SocketException"));

        call(&mut vm, "java/net/ServerSocket", crate::vm::METHOD_CLOSE, "V", None, false, &[server]).unwrap();
        assert_eq!(call(&mut vm, "java/net/ServerSocket", "isBound", "Z", None, false, &[server]).unwrap(), Some(1));
        assert_eq!(call(&mut vm, "java/net/ServerSocket", "isClosed", "Z", None, false, &[server]).unwrap(), Some(1));
    }

    #[test]
    fn uri_and_url_arm_semantics() {
        let mut vm = Vm::new();
        let opaque = make_uri(&mut vm, "mailto:someone@example.com?subject=hi");
        assert_eq!(call(&mut vm, "java/net/URI", "getPath", "L", None, false, &[opaque]).unwrap(), Some(0));
        assert_eq!(call(&mut vm, "java/net/URI", "getQuery", "L", None, false, &[opaque]).unwrap(), Some(0));
        let scheme = call(&mut vm, "java/net/URI", "getScheme", "L", None, false, &[opaque]).unwrap().unwrap();
        assert_eq!(string_value(&vm, scheme).as_deref(), Some("mailto"));

        let relative = make_uri(&mut vm, "../a%20b?x=1");
        let path = call(&mut vm, "java/net/URI", "getPath", "L", None, false, &[relative]).unwrap().unwrap();
        assert_eq!(string_value(&vm, path).as_deref(), Some("../a b"));
        assert!(call(&mut vm, "java/net/URI", "toURL", "L", None, false, &[relative]).unwrap_err().contains("IllegalArgumentException"));

        let unknown = make_uri(&mut vm, "gopher://example.com/");
        assert!(call(&mut vm, "java/net/URI", "toURL", "L", None, false, &[unknown]).unwrap_err().contains("MalformedURLException"));

        let multi = instance(&mut vm, "Ljava/net/URI;");
        let scheme_id = vm.heap.alloc_string("https");
        let authority_id = vm.heap.alloc_string("example.com");
        let path_id = vm.heap.alloc_string("/a b");
        let query_id = vm.heap.alloc_string("x=1 2");
        call(&mut vm, "java/net/URI", "<init>", "VLLLLL", None, false, &[multi, scheme_id, authority_id, path_id, query_id, 0]).unwrap();
        let text = call(&mut vm, "java/net/URI", crate::vm::METHOD_TO_STRING, "L", None, false, &[multi]).unwrap().unwrap();
        assert_eq!(string_value(&vm, text).as_deref(), Some("https://example.com/a%20b?x=1%202"));

        let context = make_url(&mut vm, "http://example.com/a/b?old=1#old");
        let resolved = instance(&mut vm, "Ljava/net/URL;");
        let spec_id = vm.heap.alloc_string("../c?x=1#new");
        call(&mut vm, "java/net/URL", "<init>", "VLL", None, false, &[resolved, context, spec_id]).unwrap();
        let text = call(&mut vm, "java/net/URL", crate::vm::METHOD_TO_STRING, "L", None, false, &[resolved]).unwrap().unwrap();
        assert_eq!(string_value(&vm, text).as_deref(), Some("http://example.com/c?x=1#new"));

        let mailto = make_url(&mut vm, "MAILTO:someone@example.com#frag");
        assert_eq!(call(&mut vm, "java/net/URL", "getAuthority", "L", None, false, &[mailto]).unwrap(), Some(0));
        let protocol = call(&mut vm, "java/net/URL", "getProtocol", "L", None, false, &[mailto]).unwrap().unwrap();
        assert_eq!(string_value(&vm, protocol).as_deref(), Some("mailto"));
        let path = call(&mut vm, "java/net/URL", "getPath", "L", None, false, &[mailto]).unwrap().unwrap();
        assert_eq!(string_value(&vm, path).as_deref(), Some("someone@example.com"));
        let empty_path = make_url(&mut vm, "http://example.com");
        let path = call(&mut vm, "java/net/URL", "getPath", "L", None, false, &[empty_path]).unwrap().unwrap();
        assert_eq!(string_value(&vm, path).as_deref(), Some(""));
    }

    #[test]
    fn form_codec_arm_errors() {
        let mut vm = Vm::new();
        let text_id = vm.heap.alloc_string("caf\u{e9}");
        let latin_id = vm.heap.alloc_string("ISO-8859-1");
        let encoded = call(&mut vm, "java/net/URLEncoder", "encode", "LLL", None, true, &[text_id, latin_id]).unwrap().unwrap();
        assert_eq!(string_value(&vm, encoded).as_deref(), Some("caf%E9"));

        let bad_charset = vm.heap.alloc_string("no-such-charset");
        assert!(call(&mut vm, "java/net/URLEncoder", "encode", "LLL", None, true, &[text_id, bad_charset]).unwrap_err().contains("UnsupportedEncodingException"));
        assert!(call(&mut vm, "java/net/URLEncoder", "encode", "LLL", None, true, &[0, latin_id]).unwrap_err().contains("NullPointerException"));
        let bad_escape = vm.heap.alloc_string("a%zz");
        let utf8_id = vm.heap.alloc_string("UTF-8");
        assert!(call(&mut vm, "java/net/URLDecoder", "decode", "LLL", None, true, &[bad_escape, utf8_id]).unwrap_err().contains("IllegalArgumentException"));
    }

    #[test]
    fn http_connection_redirect_headers_and_state() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for _ in 0..4 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut byte = [0u8; 1];
                while !request.ends_with(b"\r\n\r\n") {
                    if stream.read(&mut byte).unwrap() == 0 {
                        break;
                    }

                    request.push(byte[0]);
                }

                let request = String::from_utf8_lossy(&request).into_owned();
                let response = if request.contains(" /missing ") {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\n\r\nnope"
                } else if request.contains(" /redir ") {
                    "HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\n\r\n"
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nX-Test: yes\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n"
                };
                stream.write_all(response.as_bytes()).unwrap();
            }
        });

        let mut vm = Vm::new();
        let missing = make_url(&mut vm, &format!("http://127.0.0.1:{}/missing", port));
        assert!(call(&mut vm, "java/net/URL", "openStream", "L", None, false, &[missing]).unwrap_err().contains("IOException"));

        let url = make_url(&mut vm, &format!("http://127.0.0.1:{}/redir", port));
        let conn = call(&mut vm, "java/net/URL", "openConnection", "L", None, false, &[url]).unwrap().unwrap() as u32;
        let patch_id = vm.heap.alloc_string("PATCH");
        assert!(call(&mut vm, "java/net/HttpURLConnection", "setRequestMethod", "VL", None, false, &[conn, patch_id]).unwrap_err().contains("ProtocolException"));
        let lower_id = vm.heap.alloc_string("get");
        assert!(call(&mut vm, "java/net/HttpURLConnection", "setRequestMethod", "VL", None, false, &[conn, lower_id]).unwrap_err().contains("ProtocolException"));

        let status = call(&mut vm, "java/net/HttpURLConnection", "getHeaderField", "LI", Some("(I)Ljava/lang/String;"), false, &[conn, 0]).unwrap().unwrap();
        assert_eq!(string_value(&vm, status).as_deref(), Some("HTTP/1.1 200 OK"));
        let first = call(&mut vm, "java/net/HttpURLConnection", "getHeaderField", "LI", Some("(I)Ljava/lang/String;"), false, &[conn, 1]).unwrap().unwrap();
        assert_eq!(string_value(&vm, first).as_deref(), Some("text/plain"));
        assert_eq!(call(&mut vm, "java/net/HttpURLConnection", "getContentLength", "I", None, false, &[conn]).unwrap(), Some(u32::MAX as u64));
        assert_eq!(call(&mut vm, "java/net/HttpURLConnection", "getContentLengthLong", "J", None, false, &[conn]).unwrap(), Some(u64::MAX));
        let content_type = call(&mut vm, "java/net/HttpURLConnection", "getContentType", "L", None, false, &[conn]).unwrap().unwrap();
        assert_eq!(string_value(&vm, content_type).as_deref(), Some("text/plain"));
        let key_id = vm.heap.alloc_string("X-Test");
        let value_id = vm.heap.alloc_string("late");
        assert!(call(&mut vm, "java/net/HttpURLConnection", "setRequestProperty", "VLL", None, false, &[conn, key_id, value_id]).unwrap_err().contains("IllegalStateException"));
        assert!(call(&mut vm, "java/net/HttpURLConnection", "setDoInput", "VZ", None, false, &[conn, 1]).unwrap_err().contains("IllegalStateException"));
        let method_id = vm.heap.alloc_string("POST");
        assert!(call(&mut vm, "java/net/HttpURLConnection", "setRequestMethod", "VL", None, false, &[conn, method_id]).unwrap_err().contains("ProtocolException"));

        let final_url = make_url(&mut vm, &format!("http://127.0.0.1:{}/final", port));
        let no_input = call(&mut vm, "java/net/URL", "openConnection", "L", None, false, &[final_url]).unwrap().unwrap() as u32;
        call(&mut vm, "java/net/HttpURLConnection", "setDoInput", "VZ", None, false, &[no_input, 0]).unwrap();
        assert!(call(&mut vm, "java/net/HttpURLConnection", "getInputStream", "L", None, false, &[no_input]).unwrap_err().contains("ProtocolException"));

        let output_conn = call(&mut vm, "java/net/URL", "openConnection", "L", None, false, &[final_url]).unwrap().unwrap() as u32;
        call(&mut vm, "java/net/HttpURLConnection", "setDoOutput", "VZ", None, false, &[output_conn, 1]).unwrap();
        let method = call(&mut vm, "java/net/HttpURLConnection", "getRequestMethod", "L", None, false, &[output_conn]).unwrap().unwrap();
        assert_eq!(string_value(&vm, method).as_deref(), Some("POST"));
        call(&mut vm, "java/net/HttpURLConnection", "connect", "V", None, false, &[output_conn]).unwrap();
        assert!(call(&mut vm, "java/net/HttpURLConnection", "getOutputStream", "L", None, false, &[output_conn]).unwrap_err().contains("ProtocolException"));

        server.join().unwrap();
    }
}
