pub mod primitives;
pub mod reflect;
pub mod string;

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::native::common::to_i8_vec;
use crate::native::context::NativeContext;
use crate::vm::{ArrayData, DalvikObject};

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    let clean = ctx.class.trim_matches(['L', ';']);

    if clean.starts_with("java/lang/reflect") {
        if let Some(res) = reflect::invoke(ctx) {
            return Some(res);
        }
    }
    if clean == "java/lang/String" || clean == "java/lang/StringBuilder" {
        if let Some(res) = string::invoke(ctx) {
            return Some(res);
        }
    }
    if let Some(res) = primitives::invoke(ctx) {
        return Some(res);
    }

    match (clean, ctx.method) {
        ("java/lang/Object", "<init>") => Some(ctx.ok_void()),
        ("java/lang/Package", "getName") => {
            let this_id = ctx.arg(0);
            let name_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("name").copied().unwrap_or(0)
                }
                _ => 0,
            };
            Some(ctx.ok_val(name_id as u64))
        }
        ("java/lang/Package", "getPackage") => {
            let mut fields = HashMap::new();
            if let Some(&name_id) = ctx.args.first() {
                fields.insert("name".to_string(), name_id);
            }
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Package;".to_string(),
                fields,
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Object", "hashCode") => {
            let this_id = ctx.arg(0);
            Some(ctx.ok_val(this_id as u64))
        }
        ("java/lang/Object", "equals") => {
            let a = ctx.arg(0);
            let b = ctx.arg(1);
            Some(ctx.ok_bool(a == b))
        }
        ("java/lang/Object", "getClass") => {
            let this_id = ctx.arg(0);
            let class_str = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => class_name.clone(),
                Some(DalvikObject::String(_)) => "Ljava/lang/String;".to_string(),
                Some(DalvikObject::Array { element_type, .. }) => format!("[{}", element_type),
                _ => "Ljava/lang/Object;".to_string(),
            };
            let id = ctx.vm.heap.alloc(DalvikObject::Class(class_str));
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Object", "toString") => {
            let this_id = ctx.arg(0);
            let s = format!("java.lang.Object@{:x}", this_id);
            let id = ctx.vm.heap.alloc_string(&s);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Object", "clone") => {
            let this_id = ctx.arg(0);
            if this_id == 0 {
                return Some(Err("NullPointerException in clone".to_string()));
            }
            let cloned = match ctx.vm.heap.get(this_id) {
                Some(obj) => obj.clone(),
                None => return Some(Err("NullPointerException in clone".to_string())),
            };
            let new_id = ctx.vm.heap.alloc(cloned);
            Some(ctx.ok_val(new_id as u64))
        }

        ("java/lang/Class", "getName") => {
            let this_id = ctx.arg(0);
            let name = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) => {
                    desc.trim_matches(['L', ';']).replace('/', ".")
                }
                _ => "java.lang.Object".to_string(),
            };
            let id = ctx.vm.heap.alloc_string(&name);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Class", "getPackage") => {
            let this_id = ctx.arg(0);
            let pkg_name = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) => {
                    let binary = desc.trim_matches(['L', ';']).replace('/', ".");
                    match binary.rfind('.') {
                        Some(i) => binary[..i].to_string(),
                        None => String::new(),
                    }
                }
                _ => String::new(),
            };
            let name_id = ctx.vm.heap.alloc_string(&pkg_name);
            let mut fields = HashMap::new();
            fields.insert("name".to_string(), name_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Package;".to_string(),
                fields,
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Class", "getMethod") | ("java/lang/Class", "getDeclaredMethod") => {
            let class_id = ctx.arg(0);
            let name_id = ctx.arg(1);
            let mut fields = HashMap::new();
            fields.insert("name".to_string(), name_id);
            fields.insert("declaringClass".to_string(), class_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/reflect/Method;".to_string(),
                fields,
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Class", "getSimpleName") => {
            let this_id = ctx.arg(0);
            let name = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) => {
                    let clean_desc = desc.trim_matches(['L', ';']).replace('/', ".");
                    clean_desc
                        .split('.')
                        .last()
                        .unwrap_or(&clean_desc)
                        .to_string()
                }
                _ => "Object".to_string(),
            };
            let id = ctx.vm.heap.alloc_string(&name);
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Class", "getClassLoader") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/ClassLoader;".to_string(),
                fields: HashMap::new(),
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Class", "getResourceAsStream")
        | ("java/lang/ClassLoader", "getResourceAsStream") => {
            let this_id = ctx.arg(0);
            let name_id = ctx.arg(1);
            let name = ctx.vm.heap.get_string(name_id).unwrap_or("").to_string();
            if name.is_empty() {
                return Some(ctx.ok_val(0));
            }
            let res_path = if name.starts_with('/') {
                name[1..].to_string()
            } else {
                let class_name = if let Some(DalvikObject::Class(c)) = ctx.vm.heap.get(this_id) {
                    c.clone()
                } else if let Some(DalvikObject::Instance { class_name, .. }) =
                    ctx.vm.heap.get(this_id)
                {
                    class_name.clone()
                } else {
                    "".to_string()
                };
                let clean_cn = class_name.trim_matches(['L', ';']).replace('.', "/");
                if let Some(idx) = clean_cn.rfind('/') {
                    format!("{}/{}", &clean_cn[..idx], name)
                } else {
                    name.clone()
                }
            };

            let mut found_bytes = None;
            if let Some(cp) = ctx.vm.properties.get("java.class.path").cloned() {
                for entry in cp.split([';', ':']).filter(|s| !s.is_empty()) {
                    if let Ok(file) = std::fs::File::open(entry) {
                        let reader = std::io::BufReader::new(file);
                        if let Ok(mut archive) = zip::ZipArchive::new(reader) {
                            let clean_res = res_path.replace('\\', "/");
                            if let Ok(mut zf) = archive.by_name(&clean_res) {
                                use std::io::Read;
                                let mut buf = Vec::new();
                                if zf.read_to_end(&mut buf).is_ok() {
                                    found_bytes = Some(buf);
                                    break;
                                }
                            }
                        }
                    }
                    let disk_path = std::path::Path::new(entry).join(&res_path);
                    if disk_path.exists() {
                        if let Ok(data) = std::fs::read(disk_path) {
                            found_bytes = Some(data);
                            break;
                        }
                    }
                }
            }
            if found_bytes.is_none() {
                let p = std::path::Path::new(&res_path);
                if p.exists() {
                    if let Ok(data) = std::fs::read(p) {
                        found_bytes = Some(data);
                    }
                }
            }

            if let Some(bytes) = found_bytes {
                let len = bytes.len();
                let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: "[B".to_string(),
                    data: ArrayData::Byte(to_i8_vec(&bytes)),
                });
                let mut stream_fields = HashMap::new();
                stream_fields.insert("buf".to_string(), arr_id);
                stream_fields.insert("pos".to_string(), 0);
                stream_fields.insert("count".to_string(), len as u32);
                let stream_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: "Ljava/io/ByteArrayInputStream;".to_string(),
                    fields: stream_fields,
                });
                return Some(ctx.ok_val(stream_id as u64));
            }
            Some(ctx.ok_val(0))
        }
        ("java/lang/Class", "desiredAssertionStatus") => Some(ctx.ok_val(0)),
        ("java/lang/Class", "forName") => {
            let name_id = ctx.arg(0);
            let name = ctx.vm.heap.get_string(name_id).unwrap_or("").to_string();
            let desc = format!("L{};", name.replace('.', "/"));
            let id = ctx.vm.heap.alloc(DalvikObject::Class(desc));
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Class", "getComponentType") => {
            let this_id = ctx.arg(0);
            let comp_type = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) if desc.starts_with('[') => desc[1..].to_string(),
                _ => "".to_string(),
            };
            if comp_type.is_empty() {
                Some(ctx.ok_val(0))
            } else {
                let id = ctx.vm.heap.alloc(DalvikObject::Class(comp_type));
                Some(ctx.ok_val(id as u64))
            }
        }
        ("java/lang/Class", "isArray") => {
            let this_id = ctx.arg(0);
            let is_arr = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) => desc.starts_with('['),
                _ => false,
            };
            Some(ctx.ok_bool(is_arr))
        }
        ("java/lang/Class", "isInstance") | ("java/lang/Class", "isAssignableFrom") => {
            Some(ctx.ok_val(1))
        }

        ("java/lang/ClassLoader", "getSystemClassLoader") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/ClassLoader;".to_string(),
                fields: HashMap::new(),
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/ClassLoader", "loadClass") => {
            let name_id = ctx.arg(1);
            let name = ctx.vm.heap.get_string(name_id).unwrap_or("").to_string();
            let desc = format!("L{};", name.replace('.', "/"));
            let id = ctx.vm.heap.alloc(DalvikObject::Class(desc));
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/AssertionError", "<init>")
        | ("java/lang/Throwable", "<init>")
        | ("java/lang/Exception", "<init>")
        | ("java/lang/RuntimeException", "<init>")
        | ("java/lang/Error", "<init>")
        | ("java/lang/ExceptionInInitializerError", "<init>") => {
            let this_id = ctx.arg(0);
            if this_id != 0 {
                ctx.vm.record_exception_trace(this_id);
            }
            if ctx.args.len() > 1 {
                let arg1 = ctx.args[1];
                if ctx.vm.heap.get_string(arg1).is_some() {
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert("detailMessage".to_string(), arg1);
                    }
                } else if let Some(DalvikObject::Instance { class_name, .. }) =
                    ctx.vm.heap.get(arg1)
                {
                    if class_name.contains("Throwable")
                        || class_name.contains("Exception")
                        || class_name.contains("Error")
                    {
                        if let Some(DalvikObject::Instance { fields, .. }) =
                            ctx.vm.heap.get_mut(this_id)
                        {
                            fields.insert("cause".to_string(), arg1);
                            fields.insert("exception".to_string(), arg1);
                        }
                    }
                }
            }
            if ctx.args.len() > 2 {
                let arg2 = ctx.args[2];
                if let Some(DalvikObject::Instance { class_name, .. }) = ctx.vm.heap.get(arg2) {
                    if class_name.contains("Throwable")
                        || class_name.contains("Exception")
                        || class_name.contains("Error")
                    {
                        if let Some(DalvikObject::Instance { fields, .. }) =
                            ctx.vm.heap.get_mut(this_id)
                        {
                            fields.insert("cause".to_string(), arg2);
                            fields.insert("exception".to_string(), arg2);
                        }
                    }
                }
            }
            Some(ctx.ok_void())
        }
        ("java/lang/ExceptionInInitializerError", "getException") => {
            let this_id = ctx.arg(0);
            let ex_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
            {
                fields
                    .get("exception")
                    .or_else(|| fields.get("cause"))
                    .copied()
                    .unwrap_or(0)
            } else {
                0
            };
            Some(ctx.ok_val(ex_id as u64))
        }
        ("java/lang/Throwable", "getMessage") | ("java/lang/Throwable", "getLocalizedMessage") => {
            let this_id = ctx.arg(0);
            let msg_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
            {
                fields
                    .get("detailMessage")
                    .or_else(|| fields.get("message"))
                    .copied()
                    .unwrap_or(0)
            } else {
                0
            };
            Some(ctx.ok_val(msg_id as u64))
        }
        ("java/lang/Throwable", "getCause") => {
            let this_id = ctx.arg(0);
            let cause_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
            {
                fields
                    .get("cause")
                    .or_else(|| fields.get("exception"))
                    .copied()
                    .unwrap_or(0)
            } else {
                0
            };
            Some(ctx.ok_val(cause_id as u64))
        }
        ("java/lang/Throwable", "initCause") => {
            let this_id = ctx.arg(0);
            let cause_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("cause".to_string(), cause_id);
                fields.insert("exception".to_string(), cause_id);
            }
            Some(ctx.ok_val(this_id as u64))
        }
        ("java/lang/Throwable", "fillInStackTrace") => {
            let this_id = ctx.arg(0);
            if this_id != 0 {
                ctx.vm.record_exception_trace(this_id);
            }
            Some(ctx.ok_val(this_id as u64))
        }
        ("java/lang/Throwable", "getStackTrace") => {
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: "Ljava/lang/StackTraceElement;".to_string(),
                data: ArrayData::Object(Vec::new()),
            });
            Some(ctx.ok_val(arr_id as u64))
        }
        ("java/lang/Throwable", "printStackTrace") => {
            let this_id = ctx.arg(0);
            let trace = if this_id != 0 {
                ctx.vm.format_exception(this_id)
            } else {
                ctx.vm.format_stack_trace()
            };
            if ctx.args.len() > 1 && ctx.args[1] != 0 {
                let mut writer_id = ctx.args[1];
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(writer_id) {
                    if let Some(&out_id) = fields.get("out") {
                        writer_id = out_id;
                    }
                }
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(writer_id) {
                    if let Some(&buf_id) = fields.get("buf") {
                        let mut prev = ctx.vm.heap.get_string(buf_id).unwrap_or("").to_string();
                        prev.push_str(&trace);
                        let new_id = ctx.vm.heap.alloc_string(&prev);
                        if let Some(DalvikObject::Instance { fields: f2, .. }) =
                            ctx.vm.heap.get_mut(writer_id)
                        {
                            f2.insert("buf".to_string(), new_id);
                        }
                    }
                }
            } else if !trace.is_empty() {
                eprintln!("{}", trace);
            }
            Some(ctx.ok_void())
        }

        ("java/lang/Enum", "<init>") => {
            let this_id = ctx.arg(0);
            let name_id = ctx.arg(1);
            let ord = ctx.arg(2);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("name".to_string(), name_id);
                fields.insert("ordinal".to_string(), ord);
            }
            Some(ctx.ok_void())
        }
        ("java/lang/Enum", "ordinal") => {
            let this_id = ctx.arg(0);
            let ord = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("ordinal").copied().unwrap_or(0)
            } else {
                0
            };
            Some(ctx.ok_val(ord as u64))
        }
        ("java/lang/Enum", "name") | ("java/lang/Enum", "toString") => {
            let this_id = ctx.arg(0);
            let name_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("name").copied().unwrap_or(0)
            } else {
                0
            };
            if name_id != 0 {
                Some(ctx.ok_val(name_id as u64))
            } else {
                let id = ctx.vm.heap.alloc_string("ENUM");
                Some(ctx.ok_val(id as u64))
            }
        }
        ("java/lang/Enum", "compareTo") => {
            let a_id = ctx.arg(0);
            let b_id = ctx.arg(1);
            let a_ord = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(a_id) {
                fields.get("ordinal").copied().unwrap_or(0) as i32
            } else {
                0
            };
            let b_ord = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(b_id) {
                fields.get("ordinal").copied().unwrap_or(0) as i32
            } else {
                0
            };
            Some(ctx.ok_val((a_ord - b_ord) as u32 as u64))
        }

        ("java/lang/System", "currentTimeMillis") => {
            let ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            Some(ctx.ok_val(ms))
        }
        ("java/lang/System", "nanoTime") => {
            let ns = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64;
            Some(ctx.ok_val(ns))
        }
        ("java/lang/System", "identityHashCode") => {
            let obj = ctx.arg(0);
            Some(ctx.ok_val(obj as u64))
        }
        ("java/lang/System", "getProperty") => {
            let key_id = ctx.arg(0);
            let key = ctx.vm.heap.get_string(key_id).unwrap_or("").to_string();
            if let Some(val) = ctx.vm.properties.get(&key) {
                let id = ctx.vm.heap.alloc_string(val);
                Some(ctx.ok_val(id as u64))
            } else if ctx.args.len() > 1 {
                Some(ctx.ok_val(ctx.args[1] as u64))
            } else {
                Some(ctx.ok_val(0))
            }
        }
        ("java/lang/System", "setProperty") => {
            let key_id = ctx.arg(0);
            let val_id = ctx.arg(1);
            let key = ctx.vm.heap.get_string(key_id).unwrap_or("").to_string();
            let val = ctx.vm.heap.get_string(val_id).unwrap_or("").to_string();
            ctx.vm.properties.insert(key, val);
            Some(ctx.ok_val(val_id as u64))
        }
        ("java/lang/System", "getProperties") => {
            let mut fields = HashMap::new();
            let mut size = 0u32;
            for (k, v) in ctx.vm.properties.iter() {
                fields.insert(format!("key_{}", size), ctx.vm.heap.alloc_string(k));
                fields.insert(format!("val_{}", size), ctx.vm.heap.alloc_string(v));
                size += 1;
            }
            fields.insert("_size".to_string(), size);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/Properties;".to_string(),
                fields,
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/System", "exit") => {
            use std::io::Write;
            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().flush();
            let code = ctx.arg_i32(0);
            if code != 0 {
                eprintln!("[dalvikvm] System.exit({}) called from:", code);
                if let Some(ex_id) = ctx.vm.caught_exception {
                    eprintln!("[dalvikvm] Last caught exception:");
                    eprint!("{}", ctx.vm.format_exception(ex_id));
                }
            }
            std::process::exit(code);
        }
        ("java/lang/System", "arraycopy") => {
            let src_id = ctx.arg(0);
            let src_pos = ctx.arg(1) as usize;
            let dst_id = ctx.arg(2);
            let dst_pos = ctx.arg(3) as usize;
            let length = ctx.args.get(4).copied().unwrap_or(0) as usize;

            if src_id == 0 || dst_id == 0 {
                return Some(Err("NullPointerException in arraycopy".to_string()));
            }

            if length == 0 {
                return Some(ctx.ok_void());
            }

            let src_clone = match ctx.vm.heap.get(src_id) {
                Some(DalvikObject::Array { data, .. }) => data.clone(),
                _ => {
                    return Some(Err(
                        "ArrayStoreException in arraycopy: src is not an array".to_string(),
                    ))
                }
            };

            match ctx.vm.heap.get_mut(dst_id) {
                Some(DalvikObject::Array {
                    data: dst_data, ..
                }) => match (&src_clone, dst_data) {
                    (ArrayData::Int(s), ArrayData::Int(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Byte(s), ArrayData::Byte(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Boolean(s), ArrayData::Boolean(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Char(s), ArrayData::Char(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Short(s), ArrayData::Short(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Long(s), ArrayData::Long(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Float(s), ArrayData::Float(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Double(s), ArrayData::Double(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    (ArrayData::Object(s), ArrayData::Object(d)) => {
                        d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                    }
                    _ => {
                        return Some(Err(
                            "ArrayStoreException in arraycopy: incompatible array types"
                                .to_string(),
                        ))
                    }
                },
                _ => {
                    return Some(Err(
                        "ArrayStoreException in arraycopy: dst is not an array".to_string(),
                    ))
                }
            }
            Some(ctx.ok_void())
        }
        ("java/lang/System", "getenv") => {
            if ctx.args.len() > 1 {
                let name_id = ctx.arg(0);
                let name = ctx.vm.heap.get_string(name_id).unwrap_or("");
                if let Ok(val) = std::env::var(name) {
                    let id = ctx.vm.heap.alloc_string(&val);
                    return Some(ctx.ok_val(id as u64));
                }
            }
            Some(ctx.ok_val(0))
        }

        ("java/lang/Runtime", "getRuntime") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Runtime;".to_string(),
                fields: HashMap::new(),
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Runtime", "availableProcessors") => {
            let cores = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4) as u64;
            Some(ctx.ok_val(cores))
        }
        ("java/lang/Runtime", "maxMemory") | ("java/lang/Runtime", "totalMemory") => {
            Some(ctx.ok_val(ctx.vm.max_heap_bytes as u64))
        }
        ("java/lang/Runtime", "freeMemory") => {
            Some(ctx.ok_val((ctx.vm.max_heap_bytes / 2) as u64))
        }
        ("java/lang/Runtime", "gc") => Some(ctx.ok_void()),

        ("java/lang/Thread", "currentThread") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/Thread;".to_string(),
                fields: HashMap::new(),
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Thread", "getName") => {
            let id = ctx.vm.heap.alloc_string("main");
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Thread", "getContextClassLoader") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/lang/ClassLoader;".to_string(),
                fields: HashMap::new(),
            });
            Some(ctx.ok_val(id as u64))
        }
        ("java/lang/Thread", "setContextClassLoader") => Some(ctx.ok_void()),

        ("java/lang/Math", "min") => {
            if ctx.shorty.starts_with("III") {
                let a = ctx.arg_i32(0);
                let b = ctx.arg_i32(1);
                Some(ctx.ok_val(a.min(b) as u32 as u64))
            } else {
                let a = (ctx.arg(0) as u64) | ((ctx.arg(1) as u64) << 32);
                let b = (ctx.arg(2) as u64) | ((ctx.arg(3) as u64) << 32);
                Some(ctx.ok_val((a as i64).min(b as i64) as u64))
            }
        }
        ("java/lang/Math", "max") => {
            if ctx.shorty.starts_with("III") {
                let a = ctx.arg_i32(0);
                let b = ctx.arg_i32(1);
                Some(ctx.ok_val(a.max(b) as u32 as u64))
            } else {
                let a = (ctx.arg(0) as u64) | ((ctx.arg(1) as u64) << 32);
                let b = (ctx.arg(2) as u64) | ((ctx.arg(3) as u64) << 32);
                Some(ctx.ok_val((a as i64).max(b as i64) as u64))
            }
        }
        ("java/lang/Math", "abs") => {
            if ctx.shorty.starts_with("II") {
                let a = ctx.arg_i32(0);
                Some(ctx.ok_val(a.abs() as u32 as u64))
            } else {
                let a = (ctx.arg(0) as u64) | ((ctx.arg(1) as u64) << 32);
                Some(ctx.ok_val((a as i64).abs() as u64))
            }
        }
        ("java/lang/Math", "sqrt") => {
            let bits = (ctx.arg(0) as u64) | ((ctx.arg(1) as u64) << 32);
            let val = f64::from_bits(bits).sqrt();
            Some(ctx.ok_val(val.to_bits()))
        }
        ("java/lang/Math", "ceil") => {
            let bits = (ctx.arg(0) as u64) | ((ctx.arg(1) as u64) << 32);
            let v = f64::from_bits(bits);
            Some(ctx.ok_val(v.ceil().to_bits()))
        }
        ("java/lang/Math", "floor") => {
            let bits = (ctx.arg(0) as u64) | ((ctx.arg(1) as u64) << 32);
            let v = f64::from_bits(bits);
            Some(ctx.ok_val(v.floor().to_bits()))
        }

        _ => None,
    }
}
