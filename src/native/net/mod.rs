use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use crate::native::common::{to_i8_vec, to_u8_vec};
use crate::native::context::NativeContext;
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

    if let Some(stream_arc) = s {
        let mut stream = stream_arc.lock().map_err(|e| e.to_string())?;
        stream.flush().map_err(|e| format!("java.io.IOException: {}", e))?;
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
                Err(e) => return Err(format!("java.io.IOException: {}", e)),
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
        Err(e) => Err(format!("java.io.IOException: {}", e)),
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
        stream.write_all(&slice).map_err(|e| format!("java.io.IOException: {}", e))?;
    } else {
        let mut stream = stream_arc.lock().map_err(|e| e.to_string())?;
        stream.write_all(&[arg1 as u8]).map_err(|e| format!("java.io.IOException: {}", e))?;
    }

    Ok(None)
}

struct ParsedUrl {
    protocol: String,
    authority: String,
    host: String,
    port: i32,
    path: String,
    query: Option<String>,
    ref_part: Option<String>,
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
    let colon_pos = spec.find(':')
        .ok_or_else(|| format!("java.net.MalformedURLException: no protocol: {}", spec))?;

    let protocol = &spec[..colon_pos].to_ascii_lowercase();
    if protocol.is_empty() || !protocol.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
        return Err(format!("java.net.MalformedURLException: unknown protocol: {}", protocol));
    }

    let rest = &spec[colon_pos + 1..];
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

    let (authority, host, port, path) = if rest_no_query.starts_with("//") {
        let after_slashes = &rest_no_query[2..];
        let (authority, p) = if let Some(slash_idx) = after_slashes.find('/') {
            (&after_slashes[..slash_idx], &after_slashes[slash_idx..])
        } else {
            (after_slashes, "")
        };

        let (h, pt) = parse_authority(authority)?;
        let p_str = if p.is_empty() {
            if protocol == "http" || protocol == "https" {
                "/".to_string()
            } else {
                "".to_string()
            }
        } else {
            p.to_string()
        };

        (authority.to_string(), h, pt, p_str)
    } else {
        (String::new(), String::new(), -1, rest_no_query.to_string())
    };

    Ok(ParsedUrl {
        protocol: protocol.to_string(),
        authority,
        host,
        port,
        path,
        query,
        ref_part,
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
        "GET" | "POST" | "HEAD" | "OPTIONS" | "PUT" | "DELETE" | "TRACE" | "PATCH" => {}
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

fn parse_http_response(raw: &[u8]) -> Result<(i32, String, Vec<(String, String)>, Vec<u8>), String> {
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
    let mut content_length: Option<usize> = None;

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
                content_length = Some(val.parse::<usize>().map_err(|_| "java.io.IOException: Invalid Content-Length".to_string())?);
            }

            headers.push((key, val));
        }
    }

    let final_body = if is_chunked {
        decode_chunked(body_bytes)?
    } else if let Some(len) = content_length {
        if body_bytes.len() < len {
            return Err("java.io.IOException: Truncated HTTP response".to_string());
        }

        body_bytes[..len].to_vec()
    } else {
        body_bytes.to_vec()
    };

    Ok((status_code, if reason_phrase.is_empty() { "OK".to_string() } else { reason_phrase }, headers, final_body))
}

fn execute_connection(vm: &mut Vm, conn_id: u32) -> Result<(), String> {
    let url_id = match vm.heap.get(conn_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("url").copied().unwrap_or(0),
        _ => return Err("java.lang.NullPointerException".to_string()),
    };

    let (protocol, host, port, path, query, spec) = match vm.heap.get(url_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let p_id = fields.get("protocol").copied().unwrap_or(0);
            let h_id = fields.get("host").copied().unwrap_or(0);
            let pt = fields.get("port").copied().unwrap_or(u32::MAX) as i32;
            let path_id = fields.get("path").copied().unwrap_or(0);
            let q_id = fields.get("query").copied().unwrap_or(0);
            let s_id = fields.get("spec").copied().unwrap_or(0);

            (
                vm.heap.get_string(p_id).unwrap_or("").to_string(),
                vm.heap.get_string(h_id).unwrap_or("").to_string(),
                pt,
                vm.heap.get_string(path_id).unwrap_or("/").to_string(),
                vm.heap.get_string(q_id).map(|s| s.to_string()),
                vm.heap.get_string(s_id).unwrap_or("").to_string(),
            )
        }
        _ => return Err("java.lang.NullPointerException".to_string()),
    };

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

        let mut stream_fields = crate::fast_hash::FastHashMap::default();
        stream_fields.insert("buf".to_string(), arr_id);
        stream_fields.insert("pos".to_string(), 0);
        stream_fields.insert("count".to_string(), len as u32);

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
            fields.insert("contentLength".to_string(), len as u32);
        }

        return Ok(());
    }

    if protocol == "http" {
        let actual_port = if port == -1 {
            80
        } else {
            match validate_port(port) {
                Ok(p) => p,
                Err(_) => return Err(format!("java.net.MalformedURLException: Invalid port number: {}", port)),
            }
        };
        let addr_str = format!("{}:{}", host, actual_port);
        let (connect_timeout, read_timeout, method_str, do_output, out_stream_id, chunk_length, fixed_length) = {
            match vm.heap.get(conn_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let ct = fields.get("connectTimeout").copied().unwrap_or(0);
                    let rt = fields.get("readTimeout").copied().unwrap_or(0);
                    let m_id = fields.get("method").copied().unwrap_or(0);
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

                    (ct, rt, m, do_out, out_s, chunk, fixed)
                }
                _ => (0, 0, "GET".to_string(), false, 0, None, None),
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
                let k = vm.heap.get_string(k_id).unwrap_or("").to_string();
                let v = vm.heap.get_string(v_id).unwrap_or("").to_string();
                request_headers.push((k, v));
            }
        }

        let full_path = match query {
            Some(q) => format!("{}?{}", path, q),
            None => path,
        };

        validate_http_request(&method_str, &host, &full_path, &request_headers)?;

        let addrs: Vec<SocketAddr> = addr_str.to_socket_addrs()
            .map_err(|e| format!("java.net.UnknownHostException: {}", e))?
            .collect();

        if addrs.is_empty() {
            return Err(format!("java.net.UnknownHostException: {}", host));
        }

        let mut stream = if connect_timeout > 0 {
            TcpStream::connect_timeout(&addrs[0], Duration::from_millis(connect_timeout as u64))
        } else {
            TcpStream::connect(&addrs[0])
        }.map_err(|e| format!("java.net.ConnectException: {}", e))?;

        if read_timeout > 0 {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(read_timeout as u64)));
        }

        let body_bytes = if do_output && out_stream_id != 0 {
            match vm.heap.get(out_stream_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let buf_id = fields.get("buf").copied().unwrap_or(0);
                    let count = fields.get("count").copied().unwrap_or(0) as usize;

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

        let mut req = format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nUser-Agent: DalvikVM/1.0\r\n",
            method_str, full_path, host
        );

        if let Some(header) = framing_header {
            req.push_str(&header);
        }

        for (k, v) in &request_headers {
            if k.eq_ignore_ascii_case("content-length") || k.eq_ignore_ascii_case("transfer-encoding") {
                continue;
            }

            req.push_str(&format!("{}: {}\r\n", k, v));
        }

        req.push_str("\r\n");

        stream.write_all(req.as_bytes())
            .map_err(|e| format!("java.io.IOException: {}", e))?;

        if !framed_body.is_empty() {
            stream.write_all(&framed_body)
                .map_err(|e| format!("java.io.IOException: {}", e))?;
        }

        stream.flush().map_err(|e| format!("java.io.IOException: {}", e))?;

        let mut resp_raw = Vec::new();
        std::io::Read::by_ref(&mut stream).take(MAX_BUFFERED_RESPONSE_BYTES + 1).read_to_end(&mut resp_raw)
            .map_err(|e| format!("java.io.IOException: {}", e))?;
        if resp_raw.len() as u64 > MAX_BUFFERED_RESPONSE_BYTES {
            return Err("java.io.IOException: response too large to buffer".to_string());
        }

        let (code, msg, headers, body) = parse_http_response(&resp_raw)?;
        let msg_id = vm.heap.alloc_string(&msg);
        let body_len = body.len();
        let body_arr = vm.heap.alloc(DalvikObject::Array {
            element_type: crate::vm::intern_class_name("B"),
            data: ArrayData::Byte(to_i8_vec(&body)),
        });

        let mut strm_fields = crate::fast_hash::FastHashMap::default();
        strm_fields.insert("buf".to_string(), body_arr);
        strm_fields.insert("pos".to_string(), 0);
        strm_fields.insert("count".to_string(), body_len as u32);

        let in_id = vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/io/ByteArrayInputStream;"),
            fields: strm_fields.into(),
        });

        let hdr_pairs: Vec<(u32, u32)> = headers.iter().map(|(k, v)| {
            (vm.heap.alloc_string(k), vm.heap.alloc_string(v))
        }).collect();

        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(conn_id) {
            fields.insert("connected".to_string(), 1);
            fields.insert("responseCode".to_string(), code as u32);
            fields.insert("responseMessage".to_string(), msg_id);
            fields.insert("contentLength".to_string(), body_len as u32);

            if code < 400 {
                fields.insert("inputStream".to_string(), in_id);
            } else {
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

    let mut fields = crate::fast_hash::FastHashMap::default();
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

fn inet_ip(ctx: &NativeContext, this_id: u32) -> Option<IpAddr> {
    inet_address_ip(ctx.vm, this_id)
}

fn endpoint_ip(vm: &Vm, endpoint_id: u32) -> Result<IpAddr, String> {
    let (host_id, addr_id) = match vm.heap.get(endpoint_id) {
        Some(DalvikObject::Instance { fields, .. }) => (fields.get("host").copied().unwrap_or(0), fields.get("addr").copied().unwrap_or(0)),
        _ => return Err("java.net.SocketException: invalid endpoint".to_string()),
    };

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
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        if fields.get("closed").copied().unwrap_or(0) != 0 {
            return Err("java.net.SocketException: Socket is closed".to_string());
        }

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
        fields.insert("closed".to_string(), 0);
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

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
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
            let hostname = std::env::var("HOSTNAME").ok().filter(|h| !h.is_empty())
                .or_else(|| std::fs::read_to_string("/etc/hostname").ok().map(|h| h.trim().to_string()).filter(|h| !h.is_empty()))
                .unwrap_or_else(|| "localhost".to_string());
            let ip = resolve_host(&hostname).map(|ips| ips[0]).unwrap_or(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)));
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

        ("java/net/InetAddress", "toString")
        | ("java/net/Inet4Address", "toString")
        | ("java/net/Inet6Address", "toString") => {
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

        ("java/net/InetAddress", "equals")
        | ("java/net/Inet4Address", "equals")
        | ("java/net/Inet6Address", "equals") => {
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

        ("java/net/InetAddress", "hashCode")
        | ("java/net/Inet4Address", "hashCode")
        | ("java/net/Inet6Address", "hashCode") => {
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
            let (host_id, port, addr_id) = if ctx.args.len() == 2 {
                let pt = ctx.arg_i32(1);
                let def_host = ctx.vm.heap.alloc_string("0.0.0.0");

                (def_host, pt, 0)
            } else if ctx.args.len() >= 3 {
                let first_arg = ctx.arg(1);
                let pt = ctx.arg_i32(2);

                match ctx.vm.heap.get(first_arg) {
                    Some(DalvikObject::Instance { class_name, .. }) if class_name.contains("InetAddress") => {
                        (0, pt, first_arg)
                    }
                    _ => (first_arg, pt, 0),
                }
            } else {
                (0, 0, 0)
            };

            if let Err(e) = validate_port(port) {
                return Some(Err(e));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("host".to_string(), host_id);
                fields.insert("port".to_string(), port as u32);
                fields.insert("addr".to_string(), addr_id);
            }

            Some(ctx.ok_void())
        }

        ("java/net/InetSocketAddress", "getPort") => {
            let this_id = ctx.this();
            let pt = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("port").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(pt as u64))
        }

        ("java/net/InetSocketAddress", "getHostName") | ("java/net/InetSocketAddress", "getHostString") => {
            let this_id = ctx.this();
            let host_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let h = fields.get("host").copied().unwrap_or(0);

                    if h != 0 {
                        h
                    } else {
                        let addr = fields.get("addr").copied().unwrap_or(0);
                        match ctx.vm.heap.get(addr) {
                            Some(DalvikObject::Instance { fields: af, .. }) => {
                                af.get("hostName").copied().or_else(|| af.get("ip").copied()).unwrap_or(0)
                            }
                            _ => 0,
                        }
                    }
                }
                _ => 0,
            };

            Some(ctx.ok_val(host_id as u64))
        }

        ("java/net/InetSocketAddress", "getAddress") => {
            let this_id = ctx.this();
            let addr_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("addr").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(addr_id as u64))
        }
        ("java/net/InetSocketAddress", "isUnresolved") => Some(ctx.ok_bool(false)),
        ("java/net/InetSocketAddress", "toString") => {
            let this_id = ctx.this();
            let (h, pt) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let h_id = fields.get("host").copied().unwrap_or(0);
                    let port = fields.get("port").copied().unwrap_or(0) as i32;
                    let h_str = if h_id != 0 {
                        ctx.vm.heap.get_string(h_id).unwrap_or("").to_string()
                    } else {
                        let addr = fields.get("addr").copied().unwrap_or(0);

                        match ctx.vm.heap.get(addr) {
                            Some(DalvikObject::Instance { fields: af, .. }) => {
                                let ip_id = af.get("ip").copied().unwrap_or(0);
                                ctx.vm.heap.get_string(ip_id).unwrap_or("").to_string()
                            }
                            _ => "".to_string(),
                        }
                    };

                    (h_str, port)
                }
                _ => ("".to_string(), 0),
            };

            let s = format!("{}:{}", h, pt);
            let sid = ctx.vm.heap.alloc_string(&s);
            Some(ctx.ok_val(sid as u64))
        }

        ("java/net/URI", "<init>") => {
            let this_id = ctx.this();
            let str_id = ctx.arg(1);

            if str_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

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

            let mut f = crate::fast_hash::FastHashMap::default();
            f.insert("string".to_string(), str_id);
            let uid = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/net/URI;"),
                fields: f.into(),
            });

            Some(ctx.ok_val(uid as u64))
        }

        ("java/net/URI", "toString") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let sid = fields.get("string").copied().unwrap_or(0);
                return Some(ctx.ok_val(sid as u64));
            }

            Some(ctx.ok_val(0))
        }

        ("java/net/URI", "getPath") => {
            let this_id = ctx.this();
            let path_str = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let sid = fields.get("string").copied().unwrap_or(0);

                ctx.vm
                    .heap
                    .get_string(sid)
                    .map(|s| s.strip_prefix("file://").unwrap_or(s).to_string())
            } else {
                None
            };

            if let Some(p) = path_str {
                let pid = ctx.vm.heap.alloc_string(&p);
                return Some(ctx.ok_val(pid as u64));
            }

            Some(ctx.ok_val(0))
        }

        ("java/net/URI", "getScheme") => {
            let this_id = ctx.this();
            let raw = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let sid = fields.get("string").copied().unwrap_or(0);

                    ctx.vm.heap.get_string(sid).unwrap_or("").to_string()
                }
                _ => String::new(),
            };

            if let Some(idx) = raw.find(':') {
                let sch = &raw[..idx];
                let id = ctx.vm.heap.alloc_string(sch);
                Some(ctx.ok_val(id as u64))
            } else {
                Some(ctx.ok_val(0))
            }
        }

        ("java/net/URI", "getHost") => {
            let this_id = ctx.this();
            let raw = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let sid = fields.get("string").copied().unwrap_or(0);

                    ctx.vm.heap.get_string(sid).unwrap_or("").to_string()
                }
                _ => String::new(),
            };

            if let Ok(parsed) = parse_url(&raw) {
                if !parsed.host.is_empty() {
                    let id = ctx.vm.heap.alloc_string(&parsed.host);
                    return Some(ctx.ok_val(id as u64));
                }
            }

            Some(ctx.ok_val(0))
        }

        ("java/net/URI", "getPort") => {
            let this_id = ctx.this();
            let raw = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let sid = fields.get("string").copied().unwrap_or(0);

                    ctx.vm.heap.get_string(sid).unwrap_or("").to_string()
                }
                _ => String::new(),
            };

            let port = parse_url(&raw).map(|p| p.port).unwrap_or(-1);
            Some(ctx.ok_val(port as u32 as u64))
        }

        ("java/net/URI", "getQuery") => {
            let this_id = ctx.this();
            let raw = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let sid = fields.get("string").copied().unwrap_or(0);

                    ctx.vm.heap.get_string(sid).unwrap_or("").to_string()
                }
                _ => String::new(),
            };

            if let Ok(parsed) = parse_url(&raw) {
                if let Some(q) = parsed.query {
                    let id = ctx.vm.heap.alloc_string(&q);
                    return Some(ctx.ok_val(id as u64));
                }
            }

            Some(ctx.ok_val(0))
        }

        ("java/net/URI", "toURL") => {
            let this_id = ctx.this();
            let sid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("string").copied().unwrap_or(0),
                _ => 0,
            };

            let spec = ctx.vm.heap.get_string(sid).unwrap_or("");
            let parsed = match parse_url(spec) {
                Ok(p) => p,
                Err(e) => return Some(Err(e)),
            };

            let proto_id = ctx.vm.heap.alloc_string(&parsed.protocol);
            let authority_id = ctx.vm.heap.alloc_string(&parsed.authority);
            let host_id = ctx.vm.heap.alloc_string(&parsed.host);
            let path_id = ctx.vm.heap.alloc_string(&parsed.path);
            let q_id = parsed.query.map(|q| ctx.vm.heap.alloc_string(&q)).unwrap_or(0);
            let ref_id = parsed.ref_part.map(|r| ctx.vm.heap.alloc_string(&r)).unwrap_or(0);
            let mut uf = crate::fast_hash::FastHashMap::default();

            uf.insert("spec".to_string(), sid);
            uf.insert("protocol".to_string(), proto_id);
            uf.insert("authority".to_string(), authority_id);
            uf.insert("host".to_string(), host_id);
            uf.insert("port".to_string(), parsed.port as u32);
            uf.insert("path".to_string(), path_id);
            uf.insert("query".to_string(), q_id);
            uf.insert("ref".to_string(), ref_id);

            let url_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/net/URL;"),
                fields: uf.into(),
            });

            Some(ctx.ok_val(url_id as u64))
        }

        ("java/net/URL", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() == 2 {
                let spec_id = ctx.arg(1);
                if spec_id == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                let spec = ctx.string_arg(1);
                let parsed = match parse_url(&spec) {
                    Ok(p) => p,
                    Err(e) => return Some(Err(e)),
                };

                let proto_id = ctx.vm.heap.alloc_string(&parsed.protocol);
                let authority_id = ctx.vm.heap.alloc_string(&parsed.authority);
                let host_id = ctx.vm.heap.alloc_string(&parsed.host);
                let path_id = ctx.vm.heap.alloc_string(&parsed.path);
                let q_id = parsed.query.map(|q| ctx.vm.heap.alloc_string(&q)).unwrap_or(0);
                let ref_id = parsed.ref_part.map(|r| ctx.vm.heap.alloc_string(&r)).unwrap_or(0);

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("spec".to_string(), spec_id);
                    fields.insert("protocol".to_string(), proto_id);
                    fields.insert("authority".to_string(), authority_id);
                    fields.insert("host".to_string(), host_id);
                    fields.insert("port".to_string(), parsed.port as u32);
                    fields.insert("path".to_string(), path_id);
                    fields.insert("query".to_string(), q_id);
                    fields.insert("ref".to_string(), ref_id);
                }
            } else if ctx.args.len() >= 4 {
                let proto = ctx.string_arg(1);
                let host = ctx.string_arg(2);
                let (port, file) = if ctx.args.len() >= 5 {
                    (ctx.arg_i32(3), ctx.string_arg(4))
                } else {
                    (-1, ctx.string_arg(3))
                };

                let port = match validate_url_port(port) {
                    Ok(p) => p,
                    Err(e) => return Some(Err(e)),
                };

                let authority = if port >= 0 {
                    format!("{}:{}", host, port)
                } else {
                    host.clone()
                };

                let spec = format!("{}://{}{}", proto, authority, file);
                let spec_id = ctx.vm.heap.alloc_string(&spec);
                let proto_id = ctx.vm.heap.alloc_string(&proto);
                let authority_id = ctx.vm.heap.alloc_string(&authority);
                let host_id = ctx.vm.heap.alloc_string(&host);
                let (path_str, q_opt) = match file.split_once('?') {
                    Some((p, q)) => (p.to_string(), Some(q.to_string())),
                    None => (file, None),
                };

                let path_id = ctx.vm.heap.alloc_string(&path_str);
                let q_id = q_opt.map(|q| ctx.vm.heap.alloc_string(&q)).unwrap_or(0);

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("spec".to_string(), spec_id);
                    fields.insert("protocol".to_string(), proto_id);
                    fields.insert("authority".to_string(), authority_id);
                    fields.insert("host".to_string(), host_id);
                    fields.insert("port".to_string(), port as u32);
                    fields.insert("path".to_string(), path_id);
                    fields.insert("query".to_string(), q_id);
                    fields.insert("ref".to_string(), 0);
                }
            }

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
                Some(DalvikObject::Instance { fields, .. }) => fields.get("path").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(pid as u64))
        }

        ("java/net/URL", "getFile") => {
            let this_id = ctx.this();
            let (path, q) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let pid = fields.get("path").copied().unwrap_or(0);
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
            let this_id = ctx.this();
            let (authority, host, port) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let aid = fields.get("authority").copied().unwrap_or(0);
                    let hid = fields.get("host").copied().unwrap_or(0);
                    let pt = fields.get("port").copied().unwrap_or(u32::MAX) as i32;

                    (ctx.vm.heap.get_string(aid).unwrap_or("").to_string(), ctx.vm.heap.get_string(hid).unwrap_or("").to_string(), pt)
                }
                _ => (String::new(), String::new(), -1),
            };

            let auth = if !authority.is_empty() {
                authority
            } else if port >= 0 {
                format!("{}:{}", host, port)
            } else {
                host
            };
            let aid = ctx.vm.heap.alloc_string(&auth);
            Some(ctx.ok_val(aid as u64))
        }

        ("java/net/URL", "toString") | ("java/net/URL", "toExternalForm") => {
            let this_id = ctx.this();
            let sid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("spec").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(sid as u64))
        }

        ("java/net/URL", "toURI") => {
            let this_id = ctx.this();
            let sid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("spec").copied().unwrap_or(0),
                _ => 0,
            };

            let mut f = crate::fast_hash::FastHashMap::default();
            f.insert("string".to_string(), sid);
            let uid = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/net/URI;"),
                fields: f.into(),
            });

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

            let mut conn_fields = crate::fast_hash::FastHashMap::default();
            conn_fields.insert("url".to_string(), this_id);
            conn_fields.insert("connected".to_string(), 0);
            conn_fields.insert("doInput".to_string(), 1);
            conn_fields.insert("doOutput".to_string(), 0);
            conn_fields.insert("connectTimeout".to_string(), 0);
            conn_fields.insert("readTimeout".to_string(), 0);
            conn_fields.insert("useCaches".to_string(), 1);
            conn_fields.insert("responseCode".to_string(), 0);

            let def_method = ctx.vm.heap.alloc_string("GET");
            conn_fields.insert("method".to_string(), def_method);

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
            let mut conn_fields = crate::fast_hash::FastHashMap::default();
            conn_fields.insert("url".to_string(), this_id);
            conn_fields.insert("connected".to_string(), 0);
            conn_fields.insert("doInput".to_string(), 1);
            conn_fields.insert("doOutput".to_string(), 0);

            let def_method = ctx.vm.heap.alloc_string("GET");
            conn_fields.insert("method".to_string(), def_method);
            let conn_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/net/HttpURLConnection;"),
                fields: conn_fields.into(),
            });

            if let Err(e) = execute_connection(ctx.vm, conn_id) {
                return Some(Err(e));
            }

            let in_id = match ctx.vm.heap.get(conn_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("inputStream").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(in_id as u64))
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
            let is_conn = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("connected").copied().unwrap_or(0),
                _ => 0,
            };

            if is_conn == 0 {
                if let Err(e) = execute_connection(ctx.vm, this_id) {
                    return Some(Err(e));
                }
            }

            let (code, in_id) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    (
                        fields.get("responseCode").copied().unwrap_or(0),
                        fields.get("inputStream").copied().unwrap_or(0),
                    )
                }
                _ => (0, 0),
            };

            if code == 0 && in_id == 0 {
                return Some(Err("java.io.IOException: no response".to_string()));
            }

            if code >= 400 {
                return Some(Err(format!("java.io.IOException: Server returned HTTP response code: {}", code)));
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
            let do_out = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("doOutput").copied().unwrap_or(0) != 0,
                _ => false,
            };

            if !do_out {
                return Some(Err("java.net.ProtocolException: cannot write to a URLConnection if doOutput=false".to_string()));
            }

            let existing = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("outputStream").copied().unwrap_or(0),
                _ => 0,
            };

            if existing != 0 {
                return Some(ctx.ok_val(existing as u64));
            }

            let out_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/ByteArrayOutputStream;"),
                fields: crate::fast_hash::FastHashMap::default().into(),
            });

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("outputStream".to_string(), out_id);
            }

            Some(ctx.ok_val(out_id as u64))
        }

        ("java/net/HttpURLConnection", "setRequestMethod")
        | ("sun/net/www/protocol/http/HttpURLConnection", "setRequestMethod") => {
            let this_id = ctx.this();
            let method = ctx.string_arg(1).to_ascii_uppercase();

            match method.as_str() {
                "GET" | "POST" | "HEAD" | "OPTIONS" | "PUT" | "DELETE" | "TRACE" | "PATCH" => {}
                _ => return Some(Err(format!("java.net.ProtocolException: Invalid HTTP method: {}", method))),
            }

            let mid = ctx.vm.heap.alloc_string(&method);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("method".to_string(), mid);
            }

            Some(ctx.ok_void())
        }

        ("java/net/HttpURLConnection", "getRequestMethod")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getRequestMethod") => {
            let this_id = ctx.this();
            let mid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("method").copied().unwrap_or(0),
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
            let vid = ctx.vm.heap.alloc_string(&val);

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
        | ("sun/net/www/protocol/http/HttpURLConnection", "getHeaderField") => {
            let this_id = ctx.this();
            let key = ctx.string_arg(1);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let count = fields.get("hdr_count").copied().unwrap_or(0).min(MAX_RESPONSE_HEADERS as u32);
                for i in 0..count {
                    let kid = fields.get(&format!("hdr_k_{}", i)).copied().unwrap_or(0);
                    let k = ctx.vm.heap.get_string(kid).unwrap_or("");

                    if k.eq_ignore_ascii_case(&key) {
                        let vid = fields.get(&format!("hdr_v_{}", i)).copied().unwrap_or(0);
                        return Some(ctx.ok_val(vid as u64));
                    }
                }
            }

            Some(ctx.ok_val(0))
        }

        ("java/net/URLConnection", "getContentLength")
        | ("java/net/HttpURLConnection", "getContentLength")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getContentLength") => {
            let this_id = ctx.this();
            let len = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("contentLength").copied().unwrap_or(u32::MAX) as i32,
                _ => -1,
            };

            Some(ctx.ok_val(len as u32 as u64))
        }

        ("java/net/URLConnection", "getContentLengthLong")
        | ("java/net/HttpURLConnection", "getContentLengthLong")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getContentLengthLong") => {
            let this_id = ctx.this();
            let len = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("contentLength").copied().unwrap_or(u32::MAX) as i32 as i64,
                _ => -1,
            };

            Some(ctx.ok_val(len as u64))
        }

        ("java/net/URLConnection", "getContentType")
        | ("java/net/HttpURLConnection", "getContentType")
        | ("sun/net/www/protocol/http/HttpURLConnection", "getContentType") => {
            let this_id = ctx.this();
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
            let b = ctx.arg(1);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("doInput".to_string(), b);
            }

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
            let b = ctx.arg(1);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("doOutput".to_string(), b);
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
                fields.insert("closed".to_string(), 0);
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

        ("java/net/ServerSocket", "accept") => {
            let this_id = ctx.this();
            let (handle, closed, so_timeout) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("handle").copied().unwrap_or(0),
                    fields.get("closed").copied().unwrap_or(0) != 0,
                    fields.get("soTimeout").copied().unwrap_or(0),
                ),
                _ => (0, false, 0),
            };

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
                    Some(DalvikObject::Instance { fields, .. }) => fields.get("closed").copied().unwrap_or(0) != 0,
                    _ => true,
                }
            }) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };

            let local_port = stream.local_addr().map(|a| a.port()).unwrap_or(0);
            let s_handle = next_handle();

            if let Ok(mut map) = SOCKETS.lock() {
                map.insert(s_handle, (vm_key(ctx.vm), Arc::new(Mutex::new(stream))));
            }

            let mut sf = crate::fast_hash::FastHashMap::default();
            sf.insert("handle".to_string(), s_handle);
            sf.insert("connected".to_string(), 1);
            sf.insert("bound".to_string(), 1);
            sf.insert("closed".to_string(), 0);
            sf.insert("port".to_string(), remote_addr.port() as u32);
            sf.insert("localPort".to_string(), local_port as u32);

            let sock_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/net/Socket;"),
                fields: sf.into(),
            });

            Some(ctx.ok_val(sock_id as u64))
        }

        ("java/net/ServerSocket", "close") => {
            let this_id = ctx.this();
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("handle").copied().unwrap_or(0),
                _ => 0,
            };

            close_socket_handle_for(ctx.vm, handle);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("closed".to_string(), 1);
                fields.insert("bound".to_string(), 0);
            }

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
            let (bind_ip_id, port) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) if fields.get("bound").copied().unwrap_or(0) != 0 => {
                    (fields.get("bindIp").copied().unwrap_or(0), fields.get("port").copied().unwrap_or(0))
                }
                _ => (0, 0),
            };

            if bind_ip_id == 0 {
                return Some(ctx.ok_val(0));
            }

            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("host".to_string(), bind_ip_id);
            fields.insert("port".to_string(), port);
            fields.insert("addr".to_string(), 0);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/net/InetSocketAddress;"),
                fields: fields.into(),
            });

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
            let this_id = ctx.this();
            let closed = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("closed").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_bool(closed != 0))
        }

        ("java/net/ServerSocket", "setSoTimeout") => {
            let this_id = ctx.this();
            let timeout = match validate_timeout(ctx.arg_i32(1)) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };

            let closed = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("closed").copied().unwrap_or(0) != 0,
                _ => false,
            };

            if closed {
                return Some(Err("java.net.SocketException: Socket is closed".to_string()));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("soTimeout".to_string(), timeout);
            }

            Some(ctx.ok_void())
        }

        ("java/net/ServerSocket", "getSoTimeout") => {
            let this_id = ctx.this();
            let timeout = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("soTimeout").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(timeout as u64))
        }

        ("java/net/Socket", "<init>") => {
            let this_id = ctx.this();
            if ctx.args.len() >= 3 {
                let first_arg = ctx.arg(1);
                let port = match validate_port(ctx.arg_i32(2)) {
                    Ok(p) => p,
                    Err(e) => return Some(Err(e)),
                };

                let host_str = match ctx.vm.heap.get(first_arg) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        let ip_id = fields.get("ip").copied().unwrap_or(0);

                        match ctx.vm.heap.get_string(ip_id) {
                            Some(ip) => ip.to_string(),
                            None => return Some(Err("java.net.UnknownHostException: unresolved address".to_string())),
                        }
                    }
                    _ => ctx.string_arg(1),
                };

                let addr_str = format!("{}:{}", host_str, port);
                let addrs: Vec<SocketAddr> = match addr_str.to_socket_addrs() {
                    Ok(iter) => iter.collect(),
                    Err(e) => return Some(Err(format!("java.net.UnknownHostException: {}", e))),
                };

                if addrs.is_empty() {
                    return Some(Err(format!("java.net.UnknownHostException: {}", host_str)));
                }

                let stream = match TcpStream::connect(&addrs[0]) {
                    Ok(s) => s,
                    Err(e) => return Some(Err(format!("java.net.ConnectException: {}", e))),
                };

                let local_port = stream.local_addr().map(|a| a.port()).unwrap_or(0);
                let handle = next_handle();

                if let Ok(mut map) = SOCKETS.lock() {
                    map.insert(handle, (vm_key(ctx.vm), Arc::new(Mutex::new(stream))));
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("handle".to_string(), handle);
                    fields.insert("connected".to_string(), 1);
                    fields.insert("bound".to_string(), 1);
                    fields.insert("closed".to_string(), 0);
                    fields.insert("port".to_string(), port as u32);
                    fields.insert("localPort".to_string(), local_port as u32);
                }
            } else if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("handle".to_string(), 0);
                fields.insert("connected".to_string(), 0);
                fields.insert("bound".to_string(), 0);
                fields.insert("closed".to_string(), 0);
                fields.insert("port".to_string(), 0);
                fields.insert("localPort".to_string(), 0);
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
            let (host_str, port) = match ctx.vm.heap.get(endpoint_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let pt = fields.get("port").copied().unwrap_or(0);
                    let h_id = fields.get("host").copied().unwrap_or(0);
                    let h = if h_id != 0 {
                        ctx.vm.heap.get_string(h_id).map(|s| s.to_string())
                    } else {
                        let addr = fields.get("addr").copied().unwrap_or(0);

                        match ctx.vm.heap.get(addr) {
                            Some(DalvikObject::Instance { fields: af, .. }) => {
                                let ip_id = af.get("ip").copied().unwrap_or(0);
                                ctx.vm.heap.get_string(ip_id).map(|s| s.to_string())
                            }
                            _ => None,
                        }
                    };

                    (h, pt)
                }
                _ => (None, 0),
            };

            // Port validation first: a forged out-of-range port is an
            // IllegalArgumentException even when the host is missing.
            let port = match validate_port(port as i32) {
                Ok(p) => p,
                Err(e) => return Some(Err(e)),
            };

            let host_str = match host_str {
                Some(h) if !h.is_empty() => h,
                _ => return Some(Err("java.net.UnknownHostException: unresolved address".to_string())),
            };

            let addr_str = format!("{}:{}", host_str, port);
            let addrs: Vec<SocketAddr> = match addr_str.to_socket_addrs() {
                Ok(iter) => iter.collect(),
                Err(e) => return Some(Err(format!("java.net.UnknownHostException: {}", e))),
            };

            if addrs.is_empty() {
                return Some(Err(format!("java.net.UnknownHostException: {}", host_str)));
            }

            let stream_res = if timeout > 0 {
                TcpStream::connect_timeout(&addrs[0], Duration::from_millis(timeout as u64))
            } else {
                TcpStream::connect(&addrs[0])
            };

            let stream = match stream_res {
                Ok(s) => s,
                Err(e) => return Some(Err(format!("java.net.ConnectException: {}", e))),
            };

            let local_port = stream.local_addr().map(|a| a.port()).unwrap_or(0);
            let handle = next_handle();

            if let Ok(mut map) = SOCKETS.lock() {
                map.insert(handle, (vm_key(ctx.vm), Arc::new(Mutex::new(stream))));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("handle".to_string(), handle);
                fields.insert("connected".to_string(), 1);
                fields.insert("bound".to_string(), 1);
                fields.insert("closed".to_string(), 0);
                fields.insert("port".to_string(), port as u32);
                fields.insert("localPort".to_string(), local_port as u32);
            }

            Some(ctx.ok_void())
        }

        ("java/net/Socket", "getInputStream") => {
            let this_id = ctx.this();
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("handle").copied().unwrap_or(0),
                _ => 0,
            };

            let mut strm_fields = crate::fast_hash::FastHashMap::default();
            strm_fields.insert("socket".to_string(), this_id);
            strm_fields.insert("socket_handle".to_string(), handle);

            let strm_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/net/SocketInputStream;"),
                fields: strm_fields.into(),
            });

            Some(ctx.ok_val(strm_id as u64))
        }

        ("java/net/Socket", "getOutputStream") => {
            let this_id = ctx.this();
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("handle").copied().unwrap_or(0),
                _ => 0,
            };

            let mut strm_fields = crate::fast_hash::FastHashMap::default();
            strm_fields.insert("socket".to_string(), this_id);
            strm_fields.insert("socket_handle".to_string(), handle);

            let strm_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/net/SocketOutputStream;"),
                fields: strm_fields.into(),
            });

            Some(ctx.ok_val(strm_id as u64))
        }

        ("java/net/Socket", "close") => {
            let this_id = ctx.this();
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("handle").copied().unwrap_or(0),
                _ => 0,
            };

            close_socket_handle_for(ctx.vm, handle);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("closed".to_string(), 1);
                fields.insert("connected".to_string(), 0);
            }

            Some(ctx.ok_void())
        }

        ("java/net/Socket", "isConnected") => {
            let this_id = ctx.this();
            let conn = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("connected").copied().unwrap_or(0) == 1 && fields.get("closed").copied().unwrap_or(0) == 0
                }
                _ => false,
            };

            Some(ctx.ok_bool(conn))
        }

        ("java/net/Socket", "isClosed") => {
            let this_id = ctx.this();
            let closed = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("closed").copied().unwrap_or(0) == 1,
                _ => false,
            };

            Some(ctx.ok_bool(closed))
        }

        ("java/net/Socket", "isBound") => {
            let this_id = ctx.this();
            let bound = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("bound").copied().unwrap_or(0) == 1,
                _ => false,
            };

            Some(ctx.ok_bool(bound))
        }

        ("java/net/Socket", "getPort") => {
            let this_id = ctx.this();
            let pt = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("port").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(pt as u64))
        }

        ("java/net/Socket", "getLocalPort") => {
            let this_id = ctx.this();
            let pt = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("localPort").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(pt as u64))
        }

        ("java/net/Socket", "setSoTimeout") => {
            let this_id = ctx.this();
            let to = match validate_timeout(ctx.arg_i32(1)) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("handle").copied().unwrap_or(0),
                _ => 0,
            };

            let stream_arc = lookup_socket(ctx.vm, handle);

            if let Some(st) = stream_arc {
                let stream = match st.lock() {
                    Ok(s) => s,
                    Err(e) => return Some(Err(e.to_string())),
                };

                let dur = if to > 0 { Some(Duration::from_millis(to as u64)) } else { None };
                let _ = stream.set_read_timeout(dur);
            }

            Some(ctx.ok_void())
        }

        ("java/net/Socket", "setTcpNoDelay") => {
            let this_id = ctx.this();
            let nodelay = ctx.arg(1) != 0;
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("handle").copied().unwrap_or(0),
                _ => 0,
            };

            let stream_arc = lookup_socket(ctx.vm, handle);

            if let Some(st) = stream_arc {
                let stream = match st.lock() {
                    Ok(s) => s,
                    Err(e) => return Some(Err(e.to_string())),
                };

                let _ = stream.set_nodelay(nodelay);
            }

            Some(ctx.ok_void())
        }

        ("java/net/SocketInputStream", "read") => {
            let this_id = ctx.this();
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("socket_handle").copied().unwrap_or(0),
                _ => 0,
            };

            let args = ctx.args.to_vec();
            Some(read_socket_stream(ctx.vm, handle, &args))
        }

        ("java/net/SocketInputStream", "close") => {
            let this_id = ctx.this();
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("socket_handle").copied().unwrap_or(0),
                _ => 0,
            };

            close_socket_handle_for(ctx.vm, handle);
            Some(ctx.ok_void())
        }

        ("java/net/SocketOutputStream", "write") => {
            let this_id = ctx.this();
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("socket_handle").copied().unwrap_or(0),
                _ => 0,
            };

            let args = ctx.args.to_vec();
            Some(write_socket_stream(ctx.vm, handle, &args))
        }

        ("java/net/SocketOutputStream", "flush") => {
            let this_id = ctx.this();
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("socket_handle").copied().unwrap_or(0),
                _ => 0,
            };

            Some(match lookup_socket(ctx.vm, handle) {
                Some(stream_arc) => stream_arc.lock().map_err(|e| e.to_string()).and_then(|mut stream| stream.flush().map_err(|e| format!("java.io.IOException: {}", e))).map(|_| None),
                None => Ok(None),
            })
        }

        ("java/net/SocketOutputStream", "close") => {
            let this_id = ctx.this();
            let handle = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("socket_handle").copied().unwrap_or(0),
                _ => 0,
            };

            close_socket_handle_for(ctx.vm, handle);
            Some(ctx.ok_void())
        }

        ("java/net/URLEncoder", "encode") => {
            let s = ctx.string_arg(0);
            let mut out = String::new();

            for b in s.bytes() {
                match b {
                    b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                        out.push(b as char);
                    }
                    b' ' => out.push('+'),
                    _ => {
                        out.push_str(&format!("%{:02X}", b));
                    }
                }
            }

            let id = ctx.vm.heap.alloc_string(&out);
            Some(ctx.ok_val(id as u64))
        }

        ("java/net/URLDecoder", "decode") => {
            let s = ctx.string_arg(0);
            let mut bytes = Vec::new();
            let raw = s.as_bytes();
            let mut i = 0;

            while i < raw.len() {
                if raw[i] == b'+' {
                    bytes.push(b' ');
                    i += 1;
                } else if raw[i] == b'%' && i + 2 < raw.len() {
                    if let Ok(b) = u8::from_str_radix(std::str::from_utf8(&raw[i + 1..i + 3]).unwrap_or(""), 16) {
                        bytes.push(b);
                        i += 3;
                    } else {
                        bytes.push(raw[i]);
                        i += 1;
                    }
                } else {
                    bytes.push(raw[i]);
                    i += 1;
                }
            }

            let decoded = String::from_utf8_lossy(&bytes).to_string();
            let id = ctx.vm.heap.alloc_string(&decoded);
            Some(ctx.ok_val(id as u64))
        }

        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
