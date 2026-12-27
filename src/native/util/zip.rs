use std::sync::{Arc, Mutex};

use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};

use crate::vm::{ArrayData, DalvikObject, NativeResource};

use super::super::common::{field_u32, file_not_found, get_file_path, get_file_path_id, set_field, to_i8_vec};
use super::super::call::NativeCall;
use super::{civil_from_days, days_from_civil};

const MAX_ZIP_ENTRIES: usize = crate::vm::MAX_ZIP_ENTRIES;

fn insert_entry_long(fields: &mut crate::hash::InternalMap<String, u32>, low_key: &str, high_key: &str, value: u64) {
    fields.insert(low_key.to_string(), value as u32);
    fields.insert(high_key.to_string(), (value >> 32) as u32);
}

fn insert_entry_time(fields: &mut crate::hash::InternalMap<String, u32>, mod_time_ms: i64) {
    insert_entry_long(fields, crate::vm::FIELD_TIME_LOW, crate::vm::FIELD_TIME_HIGH, mod_time_ms as u64);
}

// Entry names almost never contain a backslash, so the cleaned
// name borrows instead of allocating a copy per lookup.
fn clean_entry_name(name: &str) -> std::borrow::Cow<'_, str> {
    if name.contains('\\') {
        std::borrow::Cow::Owned(name.replace('\\', "/"))
    } else {
        std::borrow::Cow::Borrowed(name)
    }
}

fn zip_closed(ctx: &NativeCall, id: u32) -> bool {
    match ctx.vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_CLOSED).copied().unwrap_or(0) != 0,
        _ => false,
    }
}

fn check_zip_range(off: u32, len: u32, total: usize) -> Result<(usize, usize), String> {
    if (off as i32) < 0 || (len as i32) < 0 || off as i64 + len as i64 > total as i64 {
        return Err("java.lang.IndexOutOfBoundsException".to_string());
    }

    Ok((off as usize, len as usize))
}

fn entry_long(ctx: &NativeCall, id: u32, low_key: &str, high_key: &str) -> u64 {
    match ctx.vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => match fields.get(low_key) {
            Some(&low) => (low as u64) | ((fields.get(high_key).copied().unwrap_or(0) as u64) << 32),
            None => u64::MAX,
        },
        _ => u64::MAX,
    }
}

fn set_entry_long(ctx: &mut NativeCall, id: u32, low_key: &str, high_key: &str, value: u64) {
    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(id) {
        fields.insert(low_key.to_string(), value as u32);
        fields.insert(high_key.to_string(), (value >> 32) as u32);
    }
}

// DOS date/time fields carry no zone; the JDK reads them in the default
// zone. Convert as UTC here so the value is at least the stored wall
// time, never a fabricated zero.
fn dos_to_epoch_millis(dt: zip::DateTime) -> i64 {
    // DOS month is 1-based, days_from_civil takes a 0-based month;
    // normalize so a raw month outside 1..=12 keeps its old meaning.
    let month0 = dt.month() as i32 - 1;
    let days = days_from_civil(dt.year() as i32 + month0.div_euclid(12), month0.rem_euclid(12) as u32, dt.day() as u32);
    let secs = days * 86400 + dt.hour() as i64 * 3600 + dt.minute() as i64 * 60 + dt.second() as i64;
    secs * 1000
}

enum ChecksumArg {
    One(u8),
    Array { id: u32, off: usize, len: usize },
    Empty,
}

fn checksum_arg(ctx: &NativeCall) -> Result<ChecksumArg, String> {
    if ctx.args.len() == 2 {
        let arg = ctx.arg(1);
        return Ok(match ctx.vm.heap.get(arg) {
            Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => ChecksumArg::Array { id: arg, off: 0, len: b.len() },
            _ => ChecksumArg::One((arg & 0xff) as u8),
        });
    }

    if ctx.args.len() >= 4 {
        let arr_id = ctx.arg(1);
        let total = match ctx.vm.heap.get(arr_id) {
            Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
            _ => return Err("java.lang.NullPointerException".to_string()),
        };

        let (off, len) = check_zip_range(ctx.arg(2), ctx.arg(3), total)?;
        return Ok(ChecksumArg::Array { id: arr_id, off, len });
    }

    Ok(ChecksumArg::Empty)
}

fn checksum_update(ctx: &NativeCall, arg: &ChecksumArg, mut update: impl FnMut(&[u8])) {
    match arg {
        ChecksumArg::One(byte) => update(&[*byte]),
        ChecksumArg::Empty => {}
        ChecksumArg::Array { id, off, len } => {
            if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get(*id) {
                let bytes = &b[*off..*off + *len];
                // SAFETY: i8 and u8 have the same size, alignment, and valid bit patterns; the cast only reinterprets the guest bytes for the checksum.
                let unsigned: &[u8] = unsafe { std::slice::from_raw_parts(bytes.as_ptr() as *const u8, bytes.len()) };
                update(unsigned);
            }
        }
    }
}

// Zip stream state lives in a NativeResource::ZipArchive held by
// field id on the stream instance; entries buffer in memory and the
// archive is written whole on finish, which is observably the same
// bytes a streaming writer produces for STORED and DEFLATED entries.
fn zip_entries_mut<'a>(ctx: &'a mut NativeCall, stream_id: u32) -> Option<&'a mut Vec<crate::vm::ZipEntry>> {
    let archive_id = field_u32(ctx.vm, stream_id, "zipArchive");
    match ctx.vm.heap.get_mut(archive_id) {
        Some(DalvikObject::Native(NativeResource::ZipArchive(entries))) => Some(entries),
        _ => None,
    }
}

fn zip_now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn zip_dos_time(millis: i64) -> zip::DateTime {
    // DOS time has no zone; store UTC wall time, matching the read
    // side conversion in dos_to_epoch_millis.
    let secs = millis.div_euclid(1000);
    let days = secs.div_euclid(86400);
    let tod = secs.rem_euclid(86400);
    let (hour, minute, second) = ((tod / 3600) as u8, ((tod % 3600) / 60) as u8, (tod % 60) as u8);
    // civil_from_days returns a 0-based month, DOS month is 1-based.
    let (year, month0, day) = civil_from_days(days);
    zip::DateTime::from_date_and_time(year.clamp(1980, 2107) as u16, month0 as u8 + 1, day as u8, hour, minute, second)
        .unwrap_or_default()
}

fn zip_finish(ctx: &mut NativeCall, stream_id: u32) -> Result<(), String> {
    if field_u32(ctx.vm, stream_id, "zipFinished") != 0 {
        return Ok(());
    }

    set_field(ctx.vm, stream_id, "zipCurrent", 0);
    let entries = zip_entries_mut(ctx, stream_id).map(|e| e.clone()).unwrap_or_default();
    let level = field_u32(ctx.vm, stream_id, "zipLevel") as i32;
    let comment_id = field_u32(ctx.vm, stream_id, "zipComment");
    let comment = if comment_id != 0 {
        ctx.vm.heap.get_string(comment_id).map(|s| s.to_string()).unwrap_or_default()
    } else {
        String::new()
    };

    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    if !comment.is_empty() {
        writer.set_comment(comment).map_err(|e| format!("java.util.zip.ZipException: {}", e))?;
    }

    for (name, data, method, time, entry_comment) in &entries {
        let compression = if *method == 0 {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        };
        let mut options = zip::write::SimpleFileOptions::default()
            .compression_method(compression)
            .last_modified_time(zip_dos_time(*time));
        if *method != 0 && level >= 0 {
            options = options.compression_level(Some(level.clamp(0, 9) as i64));
        }
        let _ = entry_comment;
        writer
            .start_file(name.clone(), options)
            .map_err(|e| format!("java.util.zip.ZipException: {}", e))?;
        use std::io::Write;
        writer.write_all(data).map_err(|e| format!("java.io.IOException: {}", e))?;
    }

    let cursor = writer.finish().map_err(|e| format!("java.util.zip.ZipException: {}", e))?;
    let bytes = cursor.into_inner();
    let out_id = field_u32(ctx.vm, stream_id, crate::vm::FIELD_OUT);
    crate::native::io::write_stream_bytes(ctx.vm, out_id, &bytes)?;
    set_field(ctx.vm, stream_id, "zipFinished", 1);
    Ok(())
}

fn zip_entry_object(ctx: &mut NativeCall, name: &str, size: u64, method: i32, time: i64, crc: u64) -> u32 {
    let name_id = ctx.vm.heap.alloc_string(name);
    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
    fields.insert("is_dir".to_string(), if name.ends_with('/') { 1 } else { 0 });
    insert_entry_long(&mut fields, "size_low", "size_high", size);
    fields.insert(crate::vm::FIELD_METHOD.to_string(), method as u32);
    insert_entry_long(&mut fields, "crc_low", "crc_high", crc);
    insert_entry_time(&mut fields, time);
    ctx.vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/zip/ZipEntry;"),
        fields: fields.into(),
    })
}

// Byte array argument at slot 1 with optional offset/length at
// slots 2/3: setInput, deflate and inflate share the exact check
// order (whole-array length, byte-array check, range check).
fn zip_array_range(ctx: &NativeCall) -> Result<(u32, usize, usize), String> {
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
        _ => return Err("java.lang.NullPointerException".to_string()),
    };
    let (off, len) = check_zip_range(off, len, total)?;
    Ok((arr_id, off, len))
}

fn zip_input_bytes(ctx: &NativeCall, in_arr_id: u32, in_off: usize, in_len: usize) -> Vec<u8> {
    if in_arr_id == 0 || in_off >= in_len {
        return Vec::new();
    }
    match ctx.vm.heap.get(in_arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
            let end = in_len.min(b.len());
            let start = in_off.min(end);
            b[start..end].iter().map(|&x| x as u8).collect()
        }
        _ => Vec::new(),
    }
}

fn zip_advance(ctx: &mut NativeCall, this_id: u32, in_off: usize, consumed: usize, is_stream_end: bool) {
    set_field(ctx.vm, this_id, "in_off", (in_off + consumed) as u32);
    if is_stream_end {
        set_field(ctx.vm, this_id, "finished", 1);
    }
}

pub fn invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/util/zip/ZipOutputStream", "<init>") => {
            let this_id = ctx.this();
            let out_id = ctx.arg(1);
            if out_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let archive_id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::ZipArchive(Vec::new())));
            set_field(ctx.vm, this_id, crate::vm::FIELD_OUT, out_id);
            set_field(ctx.vm, this_id, "zipArchive", archive_id);
            set_field(ctx.vm, this_id, "zipMethod", 8);
            set_field(ctx.vm, this_id, "zipLevel", (-1i32) as u32);
            Some(Ok(None))
        }

        ("java/util/zip/ZipOutputStream", "setMethod") | ("java/util/zip/ZipEntry", "setMethod") => {
            let method = ctx.arg_i32(1);
            if method != 0 && method != 8 {
                return Some(Err("java.lang.IllegalArgumentException: invalid compression method".to_string()));
            }
            let field = if ctx.class.ends_with("ZipEntry") { crate::vm::FIELD_METHOD } else { "zipMethod" };
            set_field(ctx.vm, ctx.this(), field, method as u32);
            Some(Ok(None))
        }

        ("java/util/zip/ZipOutputStream", "setLevel") => {
            let level = ctx.arg_i32(1);
            if !(-1..=9).contains(&level) {
                return Some(Err("java.lang.IllegalArgumentException: invalid compression level".to_string()));
            }
            set_field(ctx.vm, ctx.this(), "zipLevel", level as u32);
            Some(Ok(None))
        }

        ("java/util/zip/ZipOutputStream", "setComment") | ("java/util/zip/ZipEntry", "setComment") => {
            let field = if ctx.class.ends_with("ZipEntry") { "comment" } else { "zipComment" };
            set_field(ctx.vm, ctx.this(), field, ctx.arg(1));
            Some(Ok(None))
        }

        ("java/util/zip/ZipOutputStream", "putNextEntry") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, crate::vm::FIELD_CLOSED) != 0 || field_u32(ctx.vm, this_id, "zipFinished") != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }
            let entry_id = ctx.arg(1);
            if entry_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let name_id = field_u32(ctx.vm, entry_id, crate::vm::FIELD_NAME);
            let name = ctx.vm.heap.get_string(name_id).map(|s| s.to_string()).unwrap_or_default();
            let entry_method = match ctx.vm.heap.get(entry_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_METHOD).map(|&m| m as i32),
                _ => None,
            };
            let method = entry_method.unwrap_or(field_u32(ctx.vm, this_id, "zipMethod") as i32);
            let time = entry_long(ctx, entry_id, crate::vm::FIELD_TIME_LOW, crate::vm::FIELD_TIME_HIGH) as i64;
            let time = if time < 0 { zip_now_millis() } else { time };
            let comment_id = field_u32(ctx.vm, entry_id, "comment");
            let comment = if comment_id != 0 {
                ctx.vm.heap.get_string(comment_id).map(|s| s.to_string())
            } else {
                None
            };

            if method == 0 {
                let size = entry_long(ctx, entry_id, "size_low", "size_high");
                let crc = entry_long(ctx, entry_id, "crc_low", "crc_high");
                if size == u64::MAX || crc == u64::MAX {
                    return Some(Err("java.util.zip.ZipException: STORED entry missing size, compressed size, or crc".to_string()));
                }
            }

            let duplicate = zip_entries_mut(ctx, this_id)
                .map(|entries| entries.iter().any(|e| e.0 == name))
                .unwrap_or(false);
            if duplicate {
                return Some(Err(format!("java.util.zip.ZipException: duplicate entry: {}", name)));
            }

            if let Some(entries) = zip_entries_mut(ctx, this_id) {
                entries.push((name, Vec::new(), method, time, comment));
            }
            set_field(ctx.vm, this_id, "zipCurrent", 1);
            set_field(ctx.vm, this_id, "zipCurrentEntry", entry_id);
            Some(Ok(None))
        }

        ("java/util/zip/ZipOutputStream", "write") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "zipCurrent") == 0 {
                return Some(Err("java.io.IOException: no current ZIP entry".to_string()));
            }
            let bytes: Vec<u8> = if ctx.args.len() == 2 {
                let arg = ctx.arg(1);
                match ctx.vm.heap.get(arg) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.iter().map(|&x| x as u8).collect(),
                    _ => vec![(arg & 0xff) as u8],
                }
            } else {
                let arr_id = ctx.arg(1);
                let total = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                    _ => return Some(Err("java.lang.NullPointerException".to_string())),
                };
                let (off, len) = match check_zip_range(ctx.arg(2), ctx.arg(3), total) {
                    Ok(range) => range,
                    Err(e) => return Some(Err(e)),
                };
                match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
                        b[off..off + len].iter().map(|&x| x as u8).collect()
                    }
                    _ => Vec::new(),
                }
            };

            if let Some(entries) = zip_entries_mut(ctx, this_id)
                && let Some(last) = entries.last_mut() {
                last.1.extend_from_slice(&bytes);
            }
            Some(Ok(None))
        }

        ("java/util/zip/ZipOutputStream", "closeEntry") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, "zipCurrent") != 0 {
                let entry_id = field_u32(ctx.vm, this_id, "zipCurrentEntry");
                let (size, crc) = zip_entries_mut(ctx, this_id)
                    .and_then(|entries| entries.last())
                    .map(|e| {
                        let mut hasher = crc32fast::Hasher::new();
                        hasher.update(&e.1);
                        (e.1.len() as u64, hasher.finalize() as u64)
                    })
                    .unwrap_or((0, 0));
                if entry_id != 0 {
                    set_entry_long(ctx, entry_id, "size_low", "size_high", size);
                    set_entry_long(ctx, entry_id, "crc_low", "crc_high", crc);
                }
                set_field(ctx.vm, this_id, "zipCurrent", 0);
            }
            Some(Ok(None))
        }

        ("java/util/zip/ZipOutputStream", "finish") => {
            let this_id = ctx.this();
            Some(zip_finish(ctx, this_id).map(|()| None))
        }

        ("java/util/zip/ZipOutputStream", "flush") => {
            let out_id = field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_OUT);
            Some(crate::interp::invoke_instance_method_sig(ctx.vm, out_id, "flush", &[], Some("()V")).map(|_| None))
        }

        ("java/util/zip/ZipOutputStream", crate::vm::METHOD_CLOSE) => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Ok(None));
            }
            if let Err(e) = zip_finish(ctx, this_id) {
                return Some(Err(e));
            }
            set_field(ctx.vm, this_id, crate::vm::FIELD_CLOSED, 1);
            let out_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_OUT);
            Some(crate::interp::invoke_instance_method_sig(ctx.vm, out_id, "close", &[], Some("()V")).map(|_| None))
        }

        ("java/util/zip/ZipInputStream", "<init>") => {
            let this_id = ctx.this();
            let in_id = ctx.arg(1);
            if in_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            // Spool the guest stream to a temp file in bounded
            // chunks; entries then stream from disk through the
            // central reader instead of materialising in RAM.
            static SPOOL_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let spool = std::env::temp_dir().join(format!("dalvikvm-zipinput-{}-{}", std::process::id(), SPOOL_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
            let spool_result = (|| -> Result<(crate::vm::ZipDir, Option<Arc<std::fs::File>>, u64), String> {
                use std::io::Write;
                let mut file = std::fs::File::create(&spool).map_err(|e| format!("java.io.IOException: {}", e))?;
                let mut chunk = [0u8; crate::vm::ZIP_ENTRY_BUFFER_BYTES];
                loop {
                    let n = crate::native::io::read_stream_chunk(ctx.vm, in_id, &mut chunk)?;
                    if n == 0 {
                        break;
                    }
                    file.write_all(&chunk[..n]).map_err(|e| format!("java.io.IOException: {}", e))?;
                }
                drop(file);
                let len = std::fs::metadata(&spool).map(|m| m.len()).unwrap_or(0);
                if len == 0 {
                    return Ok((crate::vm::ZipDir::default(), None, 0));
                }
                let mut file = std::fs::File::open(&spool).map_err(|e| format!("java.io.IOException: {}", e))?;
                let dir = crate::vm::parse_zip_dir_file(&mut file).ok_or_else(|| "java.util.zip.ZipException: invalid zip stream".to_string())?;
                Ok((dir, Some(Arc::new(file)), len))
            })();
            let (dir, file, len) = match spool_result {
                Ok(parsed) => parsed,
                Err(e) => {
                    let _ = std::fs::remove_file(&spool);
                    return Some(Err(e));
                }
            };

            let state = crate::vm::ZipInputState { spool, file, len, dir, index: 0, current: None, budget: crate::vm::ZipBudget::streaming() };
            let state_id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::ZipInput(Arc::new(Mutex::new(state)))));
            set_field(ctx.vm, this_id, "zipInput", state_id);
            set_field(ctx.vm, this_id, crate::vm::FIELD_IN, in_id);
            Some(Ok(None))
        }

        ("java/util/zip/ZipInputStream", "getNextEntry") => {
            let this_id = ctx.this();
            if field_u32(ctx.vm, this_id, crate::vm::FIELD_CLOSED) != 0 {
                return Some(Err("java.io.IOException: Stream closed".to_string()));
            }
            let state_id = field_u32(ctx.vm, this_id, "zipInput");
            let state = match ctx.vm.heap.get(state_id) {
                Some(DalvikObject::Native(NativeResource::ZipInput(state))) => state.clone(),
                _ => return Some(Ok(Some(0))),
            };
            let entry = {
                let mut state = state.lock().unwrap();
                if let Some(current) = state.current.as_mut() {
                    let remaining = current.remaining();
                    if let Err(e) = current.skip(remaining) {
                        return Some(Err(format!("java.util.zip.ZipException: {}", e)));
                    }
                }
                state.current = None;
                let Some(name) = state.dir.order().get(state.index).cloned() else {
                    return Some(Ok(Some(0)));
                };
                let meta = state.dir.get(&name).unwrap().clone();
                state.index += 1;
                let reader = match crate::vm::ZipEntryReader::open_shared(state.file.clone().unwrap(), state.len, None, &name, &meta, state.budget.clone()) {
                    Ok(reader) => reader,
                    Err(e) => return Some(Err(format!("java.util.zip.ZipException: {}", e))),
                };
                state.current = Some(reader);
                (name, meta)
            };
            let (name, meta) = entry;
            let id = zip_entry_object(ctx, &name, meta.size(), meta.method() as i32, meta.mod_time_ms(), meta.crc() as u64);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/zip/ZipInputStream", "closeEntry") => {
            let state_id = field_u32(ctx.vm, ctx.this(), "zipInput");
            if let Some(DalvikObject::Native(NativeResource::ZipInput(state))) = ctx.vm.heap.get(state_id) {
                let state = state.clone();
                let mut state = state.lock().unwrap();
                if let Some(current) = state.current.as_mut() {
                    let remaining = current.remaining();
                    if let Err(e) = current.skip(remaining) {
                        return Some(Err(format!("java.util.zip.ZipException: {}", e)));
                    }
                }
                state.current = None;
            }
            Some(Ok(None))
        }

        ("java/util/zip/ZipInputStream", "read") => {
            let this_id = ctx.this();
            if ctx.args.len() == 1 {
                let mut byte = [0u8; 1];
                return Some(match crate::native::io::read_zip_stream_chunk(ctx.vm, this_id, &mut byte) {
                    Some(Ok(0)) | None => Ok(Some(u64::MAX)),
                    Some(Ok(_)) => Ok(Some(byte[0] as u64)),
                    Some(Err(e)) => Err(e),
                });
            }
            let arr_id = ctx.arg(1);
            if arr_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let total = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };
            let (off, len) = if ctx.args.len() >= 4 {
                match check_zip_range(ctx.arg(2), ctx.arg(3), total) {
                    Ok(range) => range,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                (0, total)
            };
            if len == 0 {
                return Some(Ok(Some(0)));
            }
            let mut chunk = vec![0u8; len.min(crate::vm::ZIP_ENTRY_BUFFER_BYTES)];
            let n = match crate::native::io::read_zip_stream_chunk(ctx.vm, this_id, &mut chunk) {
                Some(Ok(0)) | None => return Some(Ok(Some(u64::MAX))),
                Some(Ok(n)) => n,
                Some(Err(e)) => return Some(Err(e)),
            };
            if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = ctx.vm.heap.get_mut(arr_id) {
                for i in 0..n {
                    b[off + i] = chunk[i] as i8;
                }
            }
            Some(Ok(Some(n as u64)))
        }

        ("java/util/zip/ZipInputStream", "available") => {
            let state_id = field_u32(ctx.vm, ctx.this(), "zipInput");
            let remaining = match ctx.vm.heap.get(state_id) {
                Some(DalvikObject::Native(NativeResource::ZipInput(state))) => {
                    let state = state.lock().unwrap();
                    state.current.as_ref().map(|reader| reader.remaining()).unwrap_or(0)
                }
                _ => 0,
            };
            Some(Ok(Some(remaining.min(i32::MAX as u64))))
        }

        ("java/util/zip/ZipInputStream", crate::vm::METHOD_CLOSE) => {
            let this_id = ctx.this();
            crate::native::io::close_zip_stream(ctx.vm, this_id);
            set_field(ctx.vm, this_id, crate::vm::FIELD_CLOSED, 1);
            Some(Ok(None))
        }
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
                Err(e) => return Some(Err(file_not_found(&path_str, &e))),
            }

            if ctx.vm.get_zip_dir(&path_str).is_none() && ctx.vm.open_zip_archive(&path_str).is_none() {
                return Some(Err(format!("java.util.zip.ZipException: error in opening zip file {}", path_str)));
            }

            let path_id = ctx.vm.heap.alloc_string(&path_str);
            set_field(ctx.vm, this_id, crate::vm::FIELD_PATH, path_id);
            set_field(ctx.vm, this_id, crate::vm::FIELD_CLOSED, 0);

            Some(Ok(None))
        }

        ("java/util/zip/ZipFile", "getEntry") => {
            let this_id = ctx.this();
            if zip_closed(ctx, this_id) {
                return Some(Err("java.lang.IllegalStateException: zip file closed".to_string()));
            }

            let name_id = ctx.arg(1);
            let name = ctx.vm.heap.get_string(name_id).unwrap_or("").to_string();
            let clean_name = clean_entry_name(&name);
            let path_str = get_file_path(ctx.vm, this_id).unwrap_or_default();
            let dir_meta = ctx.vm.get_zip_dir(&path_str).and_then(|dir| dir.get(&clean_name).cloned());
            let mut found = dir_meta.as_ref().map(|meta| (clean_name.ends_with('/'), meta.size(), meta.mod_time_ms()));
            let mut archive_meta: Option<(i64, i32, u64, u64)> = dir_meta.as_ref().map(|meta| (meta.mod_time_ms(), meta.method() as i32, meta.crc() as u64, meta.comp_size()));

            if found.is_none()
                && let Some(mut archive) = ctx.vm.open_zip_archive(&path_str)
                && let Ok(zf) = archive.by_name(&clean_name) {
                found = Some((zf.is_dir(), zf.size(), -1));
                let method = match zf.compression() {
                    zip::CompressionMethod::Stored => 0,
                    zip::CompressionMethod::Deflated => 8,
                    _ => -1,
                };
                let time = zf.last_modified().map(dos_to_epoch_millis).unwrap_or(-1);
                archive_meta = Some((time, method, zf.crc32() as u64, zf.compressed_size()));
            }

            if let Some((is_dir, size, mod_time_ms)) = found {
                let mut f = crate::hash::InternalMap::default();
                f.insert(crate::vm::FIELD_NAME.to_string(), name_id);
                f.insert("is_dir".to_string(), if is_dir { 1 } else { 0 });
                insert_entry_long(&mut f, "size_low", "size_high", size);
                insert_entry_time(&mut f, mod_time_ms);
                if let Some((time, method, crc, compressed)) = archive_meta {
                    insert_entry_time(&mut f, time);
                    f.insert(crate::vm::FIELD_METHOD.to_string(), method as u32);
                    insert_entry_long(&mut f, "crc_low", "crc_high", crc);
                    insert_entry_long(&mut f, "csize_low", "csize_high", compressed);
                }

                if let Some(path_id) = get_file_path_id(ctx.vm, this_id) {
                    f.insert(crate::vm::FIELD_PATH.to_string(), path_id);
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
                    .get(crate::vm::FIELD_NAME)
                    .and_then(|&nid| ctx.vm.heap.get_string(nid))
                    .unwrap_or("")
                    .to_string()
            } else {
                String::new()
            };

            let clean_name = clean_entry_name(&entry_name);
            let path_str = get_file_path(ctx.vm, this_id)
                .or_else(|| get_file_path(ctx.vm, entry_id))
                .unwrap_or_default();

            match ctx.vm.open_zip_entry_stream(&path_str, &clean_name) {
                Ok(Some(reader)) => {
                    let native_id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::ZipStream(Arc::new(Mutex::new(reader)))));
                    let mut stream_fields = crate::hash::InternalMap::default();
                    stream_fields.insert("zipStream".to_string(), native_id);
                    let stream_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                        class_name: crate::vm::intern_class_name("Ljava/io/ByteArrayInputStream;"),
                        fields: stream_fields.into(),
                    });
                    return Some(Ok(Some(stream_id as u64)));
                }
                Ok(None) => {}
                Err(e) => return Some(Err(format!("java.util.zip.ZipException: {}", e))),
            }

            // Archives the central parser rejects fall back to the
            // capped materialising read; that cap is a RAM bound on
            // this fallback, not a refusal of streaming entries.
            if let Some(bytes) = ctx.vm.read_zip_entry(&path_str, &clean_name) {
                let len = bytes.len();
                let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("B"),
                    data: ArrayData::Byte(to_i8_vec(&bytes)),
                });

                let mut stream_fields = crate::hash::InternalMap::default();
                stream_fields.insert(crate::vm::FIELD_BUF.to_string(), arr_id);
                stream_fields.insert(crate::vm::FIELD_POS.to_string(), 0);
                stream_fields.insert(crate::vm::FIELD_COUNT.to_string(), len as u32);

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
                    let mut f = crate::hash::InternalMap::default();
                    f.insert(crate::vm::FIELD_NAME.to_string(), name_id);
                    f.insert("is_dir".to_string(), if is_dir { 1 } else { 0 });
                    f.insert(crate::vm::FIELD_PATH.to_string(), path_id);
                    if let Some((_, size, mod_time_ms)) = ctx.vm.zip_entry_meta(&path_str, name) {
                        insert_entry_long(&mut f, "size_low", "size_high", size);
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
                    let mut f = crate::hash::InternalMap::default();
                    f.insert(crate::vm::FIELD_NAME.to_string(), name_id);
                    f.insert("is_dir".to_string(), if is_dir { 1 } else { 0 });
                    f.insert(crate::vm::FIELD_PATH.to_string(), path_id);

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

            let mut enum_fields = crate::hash::InternalMap::default();
            enum_fields.insert("elements".to_string(), arr_id);
            enum_fields.insert(crate::vm::FIELD_CURSOR.to_string(), 0);

            let enum_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/zip/ZipFile$ZipFileEnumeration;"),
                fields: enum_fields.into(),
            });

            Some(Ok(Some(enum_id as u64)))
        }

        ("java/util/zip/ZipFile", crate::vm::METHOD_SIZE) => {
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
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_PATH) as u64)))
        }

        ("java/util/zip/ZipFile", crate::vm::METHOD_CLOSE) => {
            let this_id = ctx.this();
            set_field(ctx.vm, this_id, crate::vm::FIELD_CLOSED, 1);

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
                        fields.insert(crate::vm::FIELD_NAME.to_string(), arg_id);
                    }
                }
            }

            Some(Ok(None))
        }

        ("java/util/zip/ZipEntry", "getName") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_NAME) as u64)))
        }

        ("java/util/zip/ZipEntry", "isDirectory") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "is_dir") as u64)))
        }

        ("java/util/zip/ZipEntry", "getSize") | ("java/util/zip/ZipEntry", "getTime")
        | ("java/util/zip/ZipEntry", "getCrc") | ("java/util/zip/ZipEntry", "getCompressedSize") => {
            let (low, high) = match ctx.method {
                "getSize" => ("size_low", "size_high"),
                "getTime" => (crate::vm::FIELD_TIME_LOW, crate::vm::FIELD_TIME_HIGH),
                "getCrc" => ("crc_low", "crc_high"),
                _ => ("csize_low", "csize_high"),
            };
            Some(Ok(Some(entry_long(ctx, ctx.this(), low, high))))
        }

        ("java/util/zip/ZipEntry", "setTime") => {
            let value = ctx.arg_u64(1);
            set_entry_long(ctx, ctx.this(), crate::vm::FIELD_TIME_LOW, crate::vm::FIELD_TIME_HIGH, value);
            Some(Ok(None))
        }

        ("java/util/zip/ZipEntry", "getMethod") => {
            let this_id = ctx.this();
            match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    Some(Ok(Some(fields.get(crate::vm::FIELD_METHOD).copied().unwrap_or(u32::MAX) as u64)))
                }
                _ => Some(Ok(Some(u64::MAX))),
            }
        }

        ("java/util/zip/ZipEntry", "setCrc") | ("java/util/zip/ZipEntry", "setSize")
        | ("java/util/zip/ZipEntry", "setCompressedSize") => {
            let (low, high, max, message) = match ctx.method {
                "setCrc" => ("crc_low", "crc_high", 0xffff_ffffi64, "invalid entry CRC-32"),
                "setSize" => ("size_low", "size_high", i64::MAX, "invalid entry size"),
                _ => ("csize_low", "csize_high", i64::MAX, "invalid entry compressed size"),
            };
            let value = ctx.arg_u64(1) as i64;
            if value < 0 || value > max {
                return Some(Err(format!("java.lang.IllegalArgumentException: {}", message)));
            }
            set_entry_long(ctx, ctx.this(), low, high, value as u64);
            Some(Ok(None))
        }

        ("java/util/zip/ZipEntry", "getComment") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "comment") as u64)))
        }

        ("java/util/zip/ZipEntry", "getExtra") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "extra") as u64)))
        }

        ("java/util/zip/ZipEntry", "setExtra") => {
            set_field(ctx.vm, ctx.this(), "extra", ctx.arg(1));
            Some(Ok(None))
        }

        ("java/util/zip/ZipEntry", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let name_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_NAME);
            Some(Ok(Some(name_id as u64)))
        }

        (c, "hasMoreElements") if c.ends_with("Enumeration") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let arr_id = fields.get("elements").copied().unwrap_or(0);
                let cursor = fields.get(crate::vm::FIELD_CURSOR).copied().unwrap_or(0) as usize;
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
                let cursor = fields.get(crate::vm::FIELD_CURSOR).copied().unwrap_or(0) as usize;
                if let Some(DalvikObject::Array {
                    data: ArrayData::Object(elems),
                    ..
                }) = ctx.vm.heap.get(arr_id)
                    && cursor < elems.len() {
                    let elem = elems[cursor];
                    if let Some(DalvikObject::Instance { fields: f2, .. }) =
                        ctx.vm.heap.get_mut(this_id)
                    {
                        f2.insert(crate::vm::FIELD_CURSOR.to_string(), (cursor + 1) as u32);
                    }

                    return Some(Ok(Some(elem as u64)));
                }
            }

            Some(Ok(Some(0)))
        }

        ("java/util/zip/CRC32", "<init>") => {
            let this_id = ctx.this();
            let native_res = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::Crc32(crc32fast::Hasher::new())));
            set_field(ctx.vm, this_id, "native", native_res);

            Some(Ok(None))
        }

        ("java/util/zip/CRC32", "update") => {
            let native_id = field_u32(ctx.vm, ctx.this(), "native");

            let mut hasher = match ctx.vm.heap.get(native_id) {
                Some(DalvikObject::Native(NativeResource::Crc32(hasher))) => hasher.clone(),
                _ => return Some(Ok(None)),
            };

            let arg = match checksum_arg(ctx) {
                Ok(arg) => arg,
                Err(e) => return Some(Err(e)),
            };

            checksum_update(ctx, &arg, |chunk| hasher.update(chunk));
            if let Some(DalvikObject::Native(NativeResource::Crc32(stored))) = ctx.vm.heap.get_mut(native_id) {
                *stored = hasher;
            }

            Some(Ok(None))
        }

        ("java/util/zip/CRC32", "getValue") => {
            let native_id = field_u32(ctx.vm, ctx.this(), "native");

            let val = if let Some(DalvikObject::Native(NativeResource::Crc32(hasher))) = ctx.vm.heap.get(native_id) {
                hasher.clone().finalize() as u64
            } else { 0 };

            Some(Ok(Some(val)))
        }

        ("java/util/zip/CRC32", "reset") => {
            let native_id = field_u32(ctx.vm, ctx.this(), "native");

            if let Some(DalvikObject::Native(NativeResource::Crc32(hasher))) = ctx.vm.heap.get_mut(native_id) {
                *hasher = crc32fast::Hasher::new();
            }

            Some(Ok(None))
        }

        ("java/util/zip/Adler32", "<init>") | ("java/util/zip/Adler32", "reset") => {
            set_field(ctx.vm, ctx.this(), "a", 1);
            set_field(ctx.vm, ctx.this(), "b", 0);
            Some(Ok(None))
        }

        ("java/util/zip/Adler32", "update") => {
            let this_id = ctx.this();
            let arg = match checksum_arg(ctx) {
                Ok(arg) => arg,
                Err(e) => return Some(Err(e)),
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let mut a = fields.get("a").copied().unwrap_or(1);
                let mut b = fields.get("b").copied().unwrap_or(0);
                checksum_update(ctx, &arg, |chunk| {
                    let next = crate::dex::adler32_update(a, b, chunk);
                    a = next.0;
                    b = next.1;
                });

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("a".to_string(), a);
                    fields.insert("b".to_string(), b);
                }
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

            set_field(ctx.vm, this_id, "native", native_id);
            set_field(ctx.vm, this_id, "finished", 0);
            set_field(ctx.vm, this_id, "finish", 0);
            set_field(ctx.vm, this_id, "in_off", 0);
            set_field(ctx.vm, this_id, "in_len", 0);
            set_field(ctx.vm, this_id, "input", 0);

            Some(Ok(None))
        }

        ("java/util/zip/Deflater", "setInput") | ("java/util/zip/Inflater", "setInput") => {
            let this_id = ctx.this();
            let (arr_id, off, len) = match zip_array_range(ctx) {
                Ok(range) => range,
                Err(e) => return Some(Err(e)),
            };
            set_field(ctx.vm, this_id, "input", arr_id);
            set_field(ctx.vm, this_id, "in_off", off as u32);
            set_field(ctx.vm, this_id, "in_len", (off + len) as u32);
            Some(Ok(None))
        }

        ("java/util/zip/Deflater", "finish") => {
            let this_id = ctx.this();
            set_field(ctx.vm, this_id, "finish", 1);

            Some(Ok(None))
        }

        ("java/util/zip/Deflater", "finished") | ("java/util/zip/Inflater", "finished") => {
            Some(Ok(Some(field_u32(ctx.vm, ctx.this(), "finished") as u64)))
        }

        ("java/util/zip/Deflater", "needsInput") | ("java/util/zip/Inflater", "needsInput") => {
            let this_id = ctx.this();
            let in_off = field_u32(ctx.vm, this_id, "in_off");
            let in_len = field_u32(ctx.vm, this_id, "in_len");
            let finished = field_u32(ctx.vm, this_id, "finished");
            Some(Ok(Some(if in_off >= in_len && finished == 0 { 1 } else { 0 })))
        }

        ("java/util/zip/Deflater", "deflate") => {
            let this_id = ctx.this();
            let (out_arr_id, out_off, out_len) = match zip_array_range(ctx) {
                Ok(range) => range,
                Err(e) => return Some(Err(e)),
            };
            let native_id = field_u32(ctx.vm, this_id, "native");
            let in_arr_id = field_u32(ctx.vm, this_id, "input");
            let in_off = field_u32(ctx.vm, this_id, "in_off") as usize;
            let in_len = field_u32(ctx.vm, this_id, "in_len") as usize;
            let finish = field_u32(ctx.vm, this_id, "finish") != 0;
            if field_u32(ctx.vm, this_id, "finished") != 0 {
                return Some(Ok(Some(0)));
            }
            let compressor_arc = if let Some(DalvikObject::Native(NativeResource::Deflater(arc))) = ctx.vm.heap.get(native_id) {
                Arc::clone(arc)
            } else {
                return Some(Ok(Some(0)));
            };
            let input_bytes = zip_input_bytes(ctx, in_arr_id, in_off, in_len);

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

            zip_advance(ctx, this_id, in_off, bytes_consumed, is_stream_end);

            Some(Ok(Some(bytes_written as u64)))
        }

        ("java/util/zip/Deflater", "reset") | ("java/util/zip/Deflater", "end")
        | ("java/util/zip/Inflater", "reset") | ("java/util/zip/Inflater", "end") => {
            let this_id = ctx.this();
            let native_id = field_u32(ctx.vm, this_id, "native");
            let is_deflater = ctx.class.ends_with("Deflater");
            if is_deflater {
                if let Some(DalvikObject::Native(NativeResource::Deflater(arc))) = ctx.vm.heap.get(native_id) {
                    arc.lock().unwrap().reset();
                }
            } else {
                let nowrap = field_u32(ctx.vm, this_id, "nowrap") != 0;
                if let Some(DalvikObject::Native(NativeResource::Inflater(arc))) = ctx.vm.heap.get(native_id) {
                    arc.lock().unwrap().reset(!nowrap);
                }
            }
            if ctx.method == "reset" {
                set_field(ctx.vm, this_id, "in_off", 0);
                set_field(ctx.vm, this_id, "in_len", 0);
                if is_deflater {
                    set_field(ctx.vm, this_id, "finish", 0);
                }
                set_field(ctx.vm, this_id, "finished", 0);
            }
            Some(Ok(None))
        }

        ("java/util/zip/Deflater", "getBytesRead") | ("java/util/zip/Deflater", "getBytesWritten")
        | ("java/util/zip/Deflater", "getTotalIn") | ("java/util/zip/Deflater", "getTotalOut")
        | ("java/util/zip/Inflater", "getBytesRead") | ("java/util/zip/Inflater", "getBytesWritten")
        | ("java/util/zip/Inflater", "getTotalIn") | ("java/util/zip/Inflater", "getTotalOut") => {
            let native_id = field_u32(ctx.vm, ctx.this(), "native");
            let read = ctx.method == "getBytesRead" || ctx.method == "getTotalIn";
            let total = match ctx.vm.heap.get(native_id) {
                Some(DalvikObject::Native(NativeResource::Deflater(arc))) if ctx.class.ends_with("Deflater") => {
                    let comp = arc.lock().unwrap();
                    if read { comp.total_in() } else { comp.total_out() }
                }
                Some(DalvikObject::Native(NativeResource::Inflater(arc))) if ctx.class.ends_with("Inflater") => {
                    let decomp = arc.lock().unwrap();
                    if read { decomp.total_in() } else { decomp.total_out() }
                }
                _ => 0,
            };
            // getTotalIn/Out mask to 32 bits, getBytesRead/Written do not.
            let total = if ctx.method.starts_with("getTotal") { total & 0xffffffff } else { total };
            Some(Ok(Some(total)))
        }

        ("java/util/zip/Inflater", "<init>") => {
            let this_id = ctx.this();
            let nowrap = if ctx.args.len() >= 2 { ctx.arg(1) != 0 } else { false };
            let zlib_header = !nowrap;
            let decomp = Decompress::new(zlib_header);
            let native_id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::Inflater(Arc::new(Mutex::new(decomp)))));

            set_field(ctx.vm, this_id, "native", native_id);
            set_field(ctx.vm, this_id, "finished", 0);
            set_field(ctx.vm, this_id, "in_off", 0);
            set_field(ctx.vm, this_id, "in_len", 0);
            set_field(ctx.vm, this_id, "input", 0);
            set_field(ctx.vm, this_id, "nowrap", if nowrap { 1 } else { 0 });

            Some(Ok(None))
        }

        ("java/util/zip/Inflater", "inflate") => {
            let this_id = ctx.this();
            let (out_arr_id, out_off, out_len) = match zip_array_range(ctx) {
                Ok(range) => range,
                Err(e) => return Some(Err(e)),
            };
            let native_id = field_u32(ctx.vm, this_id, "native");
            let in_arr_id = field_u32(ctx.vm, this_id, "input");
            let in_off = field_u32(ctx.vm, this_id, "in_off") as usize;
            let in_len = field_u32(ctx.vm, this_id, "in_len") as usize;
            if field_u32(ctx.vm, this_id, "finished") != 0 {
                return Some(Ok(Some(0)));
            }
            let decompressor_arc = if let Some(DalvikObject::Native(NativeResource::Inflater(arc))) = ctx.vm.heap.get(native_id) {
                Arc::clone(arc)
            } else {
                return Some(Ok(Some(0)));
            };
            let input_bytes = zip_input_bytes(ctx, in_arr_id, in_off, in_len);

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

            zip_advance(ctx, this_id, in_off, bytes_consumed, is_stream_end);

            Some(Ok(Some(bytes_written as u64)))
        }

        _ => None,
    }
}

